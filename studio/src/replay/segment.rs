//! Only the export thread reads stored samples. It never uses the movie
//! writer's file cursor. Arcs pin the data until the last export completes.
use super::{Fragment, Movie, Result, Storage, RAM_LIMIT, TICK};
use crate::{mp4::Run, mux::audio_position};
use anyhow::{ensure, Context};
use std::{
    borrow::Cow,
    collections::VecDeque,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

pub(super) struct Segment {
    table: Fragment,
    disk: Option<(Arc<File>, u64)>,
    reserved: Option<(Arc<AtomicUsize>, usize)>,
}
impl Drop for Segment {
    fn drop(&mut self) {
        if let Some((counter, bytes)) = self.reserved.take() {
            counter.fetch_sub(bytes, Ordering::AcqRel);
        }
    }
}
fn tracks(part: &mut Fragment) -> impl Iterator<Item = &mut Run> {
    std::iter::once(&mut part.video).chain(&mut part.audio)
}
fn cut(track: &mut Run, until: u64, video: bool) {
    let mut time = track.base;
    let mut len = 0;
    let mut bytes = 0;
    for (duration, size) in track.durations.iter_mut().zip(&track.sizes) {
        if time >= until {
            break;
        }
        if time + u64::from(*duration) > until {
            if !video {
                break;
            }
            *duration = (until - time) as u32;
        }
        time += u64::from(*duration);
        bytes += *size as usize;
        len += 1;
    }
    track.durations.truncate(len);
    track.sizes.truncate(len);
    track.data.truncate(bytes);
}
impl Segment {
    pub fn bytes(&self) -> u64 {
        std::iter::once(&self.table.video)
            .chain(&self.table.audio)
            .flat_map(|run| &run.sizes)
            .map(|n| u64::from(*n))
            .sum()
    }
    pub fn start(&self) -> u64 {
        self.table.video.base
    }
    pub fn end(&self) -> u64 {
        self.table.video.end()
    }
    pub fn read(&self, until: u64) -> Result<Cow<'_, Fragment>> {
        ensure!(until > self.start(), "Empty replay range");
        let mut part = if let Some((file, offset)) = &self.disk {
            let mut reader = &**file;
            reader.seek(SeekFrom::Start(*offset))?;
            let mut part = self.table.clone();
            for run in tracks(&mut part) {
                let bytes = run.sizes.iter().map(|n| *n as usize).sum();
                run.data.resize(bytes, 0);
                reader.read_exact(&mut run.data)?;
            }
            Cow::Owned(part)
        } else {
            Cow::Borrowed(&self.table)
        };
        if self.end() >= until || part.audio.iter().any(|a| a.end() > audio_position(until)) {
            let tail = part.to_mut();
            cut(&mut tail.video, until, true);
            for t in &mut tail.audio {
                cut(t, audio_position(until), false);
            }
        }
        Ok(part)
    }
}

pub(super) struct Ring {
    entries: VecDeque<Arc<Segment>>,
    storage: Storage,
    duration: u64,
    reader: Option<Arc<File>>,
    reserved: Arc<AtomicUsize>,
}
impl Ring {
    pub fn is_disk(&self) -> bool {
        self.storage == Storage::Ssd
    }
    pub fn new(storage: Storage, seconds: u32, movie: Option<&Movie>) -> Result<Self> {
        let reader = match (storage, movie) {
            (Storage::Ssd, Some(m)) => Some(Arc::new(File::open(&m.partial)?)),
            _ => None,
        };
        Ok(Self {
            entries: VecDeque::new(),
            storage,
            duration: u64::from(seconds) * TICK,
            reader,
            reserved: Arc::default(),
        })
    }
    pub fn push(
        &mut self,
        mut table: Fragment,
        folder: &Path,
        movie: Option<&mut Movie>,
    ) -> Result<()> {
        let start = table.video.base;
        // A request made just after the previous frame can be up to a GOP
        // older than the new endpoint. Evict against the start, not the end.
        while self
            .entries
            .get(1)
            .is_some_and(|s| s.start() + self.duration <= start)
        {
            self.entries.pop_front();
        }
        let mut reserved = None;
        let disk =
            match self.storage {
                Storage::Ram => {
                    let mut cost = 0;
                    for run in tracks(&mut table) {
                        run.data.shrink_to_fit();
                        cost += run.data.capacity()
                            + 4 * (run.durations.capacity() + run.sizes.capacity());
                    }
                    while self.reserved.load(Ordering::Acquire) + cost > RAM_LIMIT
                        && !self.entries.is_empty()
                    {
                        self.entries.pop_front();
                    }
                    ensure!(self.reserved.load(Ordering::Acquire)+cost<=RAM_LIMIT,
                    "Pinned clips reached the 96 MiB replay limit. Choose SSD or reduce bitrate");
                    self.reserved.fetch_add(cost, Ordering::AcqRel);
                    reserved = Some((self.reserved.clone(), cost));
                    None
                }
                Storage::Ssd => {
                    let source = if let (Some(reader), Some(movie)) = (&self.reader, movie) {
                        (reader.clone(), movie.payload_offset(table.bytes())?)
                    } else {
                        // This file is created exclusively and removed on last close,
                        // including after process termination.
                        let mut file = tempfile::tempfile_in(folder)
                            .context("Replay cache is not writable")?;
                        for run in tracks(&mut table) {
                            file.write_all(&run.data)?;
                        }
                        (Arc::new(file), 0)
                    };
                    for run in tracks(&mut table) {
                        run.data = vec![];
                    }
                    Some(source)
                }
            };
        self.entries.push_back(Arc::new(Segment {
            table,
            disk,
            reserved,
        }));
        Ok(())
    }
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
    pub fn range(&self) -> (u64, u64) {
        (
            self.entries.front().map_or(0, |s| s.start()),
            self.entries.back().map_or(0, |s| s.end()),
        )
    }
    pub fn snapshot(&self, end: u64, seconds: u32) -> Result<Vec<Arc<Segment>>> {
        let from = end.saturating_sub(u64::from(seconds) * TICK);
        let index = self
            .entries
            .iter()
            .rposition(|s| s.start() <= from)
            .unwrap_or(0);
        let parts: Vec<_> = self
            .entries
            .iter()
            .skip(index)
            .take_while(|s| s.start() < end)
            .cloned()
            .collect();
        ensure!(!parts.is_empty(), "Replay buffer is empty");
        Ok(parts)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn segment(n: u64) -> Fragment {
        let mut part = Fragment::empty(1);
        for i in 0..4 {
            part.video
                .add(
                    n * TICK + i * TICK / 4,
                    (TICK / 4) as u32,
                    &[n as u8, i as u8],
                )
                .unwrap();
        }
        for i in 0..47 {
            part.audio[0]
                .add_aac(n * 48000 + 1024 * i, &[1; 11])
                .unwrap();
        }
        part
    }
    #[test]
    fn pinned_exports_reject_only_waiting_clips_and_keep_the_main_movie() -> Result<()> {
        use super::super::{Format, Progress, Request, Task, Video, Writer};
        use crate::avc::Parameters;
        use std::sync::mpsc::sync_channel;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("primary.mp4");
        let ring = Ring::new(Storage::Ram, 15, None)?;
        // Model the pressure from a slow export without allocating 96 MiB.
        ring.reserved.store(RAM_LIMIT, Ordering::Release);
        let (exports, _) = sync_channel(1);
        let (done, events) = sync_channel(1);
        let (tx, rx) = sync_channel(4);
        let progress = Arc::<Progress>::default();
        let writer = Writer {
            folder: dir.path().to_owned(),
            movie: Some(Movie::create(&path)?),
            ring: Some(ring),
            format: None,
            waiting: VecDeque::new(),
            exports,
            done,
            progress: progress.clone(),
        };
        let mut part = Fragment::empty(0);
        part.video.add(0, TICK as u32, &[0, 0, 0, 1, 0x65])?;
        progress.queued.store(part.bytes(), Ordering::Release);
        tx.send(Task::Init(Format {
            video: Video::default(),
            decoder: crate::codec::Config::H264(Parameters {
                sps: vec![0x67, 0x4d, 0, 0x28],
                pps: vec![0x68, 1, 2],
            }),
            audio: vec![],
        }))
        .unwrap();
        tx.send(Task::Save(Request {
            seq: 5,
            path: dir.path().join("clip.mp4"),
            seconds: 15,
            end: TICK,
            marks: vec![],
        }))
        .unwrap();
        tx.send(Task::Fragment(part)).unwrap();
        tx.send(Task::Finish(vec![])).unwrap();
        drop(tx);
        assert!(writer.run(rx)?.unwrap().contains("Pinned clips"));
        let event = events.try_recv()?;
        assert_eq!(event.seq, 5);
        assert!(event.result.is_err() && events.try_recv().is_err());
        assert!(path.is_file() && !path.with_extension("mp4.partial").exists());
        assert_eq!(progress.available_ms.load(Ordering::Acquire), 0);
        assert!(!progress.disk_full.load(Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn aac_packet_in_previous_gop_cannot_overrun_a_later_video_cut() {
        let mut ring = Ring::new(Storage::Ram, 15, None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut head = Fragment::empty(1);
        head.video.add(0, 7 * TICK as u32, &[1]).unwrap();
        head.audio[0].add(335872, 1024, &[2]).unwrap();
        ring.push(head, dir.path(), None).unwrap();
        let until = 7 * TICK + TICK / 60;
        let part = ring.entries[0].read(until).unwrap();
        assert_eq!(part.video.end(), 7 * TICK);
        assert!(part.audio[0].sizes.is_empty());
    }
    #[test]
    fn pin_early_segments_across_twenty_minutes_and_cut_without_future_packets() {
        for storage in [Storage::Ssd, Storage::Ram] {
            let dir = tempfile::tempdir().unwrap();
            let mut ring = Ring::new(storage, 15, None).unwrap();
            for n in 0..20 {
                ring.push(segment(n), dir.path(), None).unwrap();
            }
            let end = 19 * TICK + TICK / 2;
            let clip = ring.snapshot(end, 15).unwrap();
            assert_eq!(clip.len(), 16);
            for n in 20..1221 {
                ring.push(segment(n), dir.path(), None).unwrap();
            }
            assert!(ring.entries.len() <= 16);
            assert_eq!(ring.range(), (1205 * TICK, 1221 * TICK));
            assert_eq!(
                clip[0].read(end).unwrap().video.data,
                [4, 0, 4, 1, 4, 2, 4, 3]
            );
            let tail = clip.last().unwrap().read(end).unwrap();
            assert_eq!(tail.video.data, [19, 0, 19, 1]);
            assert!(tail.audio[0].end() <= audio_position(end));
            drop(ring);
            drop(tail);
            drop(clip);
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }
    #[test]
    fn ram_duration_contracts_with_audio_bursts_and_recovers_after_export() {
        let mut ring = Ring::new(Storage::Ram, 15, None).unwrap();
        let dir = Path::new(".");
        for n in 0..15 {
            ring.push(segment(n), dir, None).unwrap();
        }
        let pinned = ring.snapshot(2 * TICK, 15).unwrap();
        // Simulate older exports filling the rest of the budget without
        // allocating a full 96 MiB in this test.
        let occupied = RAM_LIMIT - ring.reserved.load(Ordering::Acquire);
        ring.reserved.fetch_add(occupied, Ordering::AcqRel);
        let mut burst = segment(15);
        burst.audio[0]
            .add_aac(15 * 48000 + 47 * 1024, &[4; 4096])
            .unwrap();
        ring.push(burst, dir, None).unwrap();
        let (first, end) = ring.range();
        assert_eq!(end, 16 * TICK);
        assert!(first > 3 * TICK && end - first < 15 * TICK);
        assert_eq!(ring.snapshot(end, 15).unwrap()[0].start(), first);
        assert!(ring.reserved.load(Ordering::Acquire) <= RAM_LIMIT);
        assert_eq!(pinned[0].read(2 * TICK).unwrap().audio[0].data[0], 1);
        drop(pinned);
        ring.reserved.fetch_sub(occupied, Ordering::AcqRel);
        for n in 16..=31 {
            ring.push(segment(n), dir, None).unwrap();
        }
        assert_eq!(ring.snapshot(32 * TICK, 15).unwrap().len(), 15);
    }
    #[test]
    fn full_length_at_one_second_cadence() {
        let mut ring = Ring::new(Storage::Ram, 1200, None).unwrap();
        for n in 0..1310 {
            ring.push(segment(n), Path::new("."), None).unwrap();
        }
        let parts = ring.snapshot(1310 * TICK, 1200).unwrap();
        assert_eq!(parts.len(), 1200);
        assert_eq!(parts[0].start(), 110 * TICK);
    }
}
