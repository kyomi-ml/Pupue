//! A rolling window of encoded packets. Cloning an Arc for a save keeps the
//! original samples alive without making a second copy of the recording.
use super::{memory_status, ram_capacity, Fragment, Result, MAX_BACKLOG, MIB, TICK};
use crate::{mp4::Run, mux::audio_position};
use anyhow::ensure;
use std::{
    borrow::Cow,
    collections::VecDeque,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

pub(super) struct Segment {
    table: Fragment,
    reserved: Arc<AtomicUsize>,
    cost: usize,
}
impl Drop for Segment {
    fn drop(&mut self) {
        self.reserved.fetch_sub(self.cost, Ordering::AcqRel);
    }
}

fn compact(table: &mut Fragment) -> usize {
    let mut cost = size_of::<Segment>() + table.audio.capacity() * size_of::<Run>();
    for run in std::iter::once(&mut table.video).chain(&mut table.audio) {
        run.data.shrink_to_fit();
        cost += run.data.capacity()
            + size_of::<u32>()
                * (run.durations.capacity() + run.sizes.capacity() + run.composition.capacity());
    }
    cost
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
        self.table.bytes() as u64
    }
    pub fn start(&self) -> u64 {
        self.table.video.base
    }
    pub fn end(&self) -> u64 {
        self.table.video.end()
    }
    pub fn read(&self, until: u64) -> Result<Cow<'_, Fragment>> {
        ensure!(until > self.start(), "Empty replay range");
        let mut part = Cow::Borrowed(&self.table);
        if self.end() > until || part.audio.iter().any(|a| a.end() > audio_position(until)) {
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
    duration: u64,
    // Includes evicted fragments still held by a slow export.
    reserved: Arc<AtomicUsize>,
    limit: usize,
}

impl Ring {
    pub fn counter(&self) -> Arc<AtomicUsize> {
        self.reserved.clone()
    }

    // Don't let a queued snapshot pin the entire budget. Even if the exporter
    // stalls, keep room for a maximum-sized incoming GOP and its sample tables.
    fn snapshot_limit(&self) -> usize {
        self.limit - (MAX_BACKLOG + 8 * MIB).min(self.limit / 5)
    }

    pub fn new(seconds: u32) -> Self {
        Self {
            entries: VecDeque::new(),
            duration: u64::from(seconds) * TICK,
            reserved: Arc::default(),
            limit: ram_capacity(),
        }
    }

    pub fn push(&mut self, table: Fragment, saving: bool) -> Result<()> {
        // Check once per GOP, off the video capture thread. If the machine is
        // short on memory, return older history rather than spilling to disk.
        let low = memory_status().is_some_and(|m| {
            m.ullAvailPhys < 384 * MIB as u64 || m.ullAvailPageFile < 256 * MIB as u64
        });
        self.push_with_pressure(table, low, saving)
    }

    fn push_with_pressure(&mut self, mut table: Fragment, low: bool, saving: bool) -> Result<()> {
        let start = table.video.base;
        let cost = compact(&mut table);
        // Keep the preceding GOP for a request between the last two keyframes.
        while self
            .entries
            .get(1)
            .is_some_and(|s| s.start() + self.duration <= start)
        {
            self.entries.pop_front();
        }
        let used = self.reserved.load(Ordering::Acquire);
        // Shrink gradually when Windows reports pressure. A slow export can
        // temporarily use the headroom without throwing away live history.
        // A queued save is waiting for this keyframe. Give the exporter the
        // history visible at keypress before applying a soft trim on the next
        // fragment. Both paths still enforce the same hard memory limit.
        let target = if low && !saving {
            used.saturating_sub(used / 8)
                .max(64 * MIB)
                .max(cost)
                .min(self.snapshot_limit())
        } else {
            self.snapshot_limit()
        };
        while let Some(oldest) = self.entries.front() {
            let next = self.reserved.load(Ordering::Acquire).saturating_add(cost);
            if next <= target || (next <= self.limit && Arc::strong_count(oldest) > 1) {
                break;
            }
            self.entries.pop_front();
        }
        ensure!(
            self.reserved.load(Ordering::Acquire).saturating_add(cost) <= self.limit,
            "Pinned clips reached the replay memory limit. Wait for the current export"
        );
        self.reserved.fetch_add(cost, Ordering::AcqRel);
        self.entries.push_back(Arc::new(Segment {
            table,
            reserved: self.reserved.clone(),
            cost,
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
        ensure!(
            self.reserved.load(Ordering::Acquire) <= self.snapshot_limit(),
            "Wait for the previous clip to finish saving"
        );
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
    use crate::mux::Movie;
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
        let ring = Ring::new(15);
        // Model the pressure from a slow export without allocating the whole budget.
        ring.reserved.store(ring.limit, Ordering::Release);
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
        let mut ring = Ring::new(15);
        let mut head = Fragment::empty(1);
        head.video.add(0, 7 * TICK as u32, &[1]).unwrap();
        head.audio[0].add(335872, 1024, &[2]).unwrap();
        ring.push(head, false).unwrap();
        let until = 7 * TICK + TICK / 60;
        let part = ring.entries[0].read(until).unwrap();
        assert_eq!(part.video.end(), 7 * TICK);
        assert!(part.audio[0].sizes.is_empty());
    }
    #[test]
    fn pin_early_segments_across_twenty_minutes_and_cut_without_future_packets() {
        let mut ring = Ring::new(15);
        for n in 0..20 {
            ring.push(segment(n), false).unwrap();
        }
        let end = 19 * TICK + TICK / 2;
        let clip = ring.snapshot(end, 15).unwrap();
        assert_eq!(clip.len(), 16);
        for n in 20..1221 {
            ring.push(segment(n), false).unwrap();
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
        let clip_bytes = ring.reserved.clone();
        drop(ring);
        drop(tail);
        drop(clip);
        assert_eq!(clip_bytes.load(Ordering::Acquire), 0);
    }
    #[test]
    fn ram_duration_contracts_with_audio_bursts_and_recovers_after_export() {
        let mut ring = Ring::new(15);

        for n in 0..15 {
            ring.push(segment(n), false).unwrap();
        }
        let pinned = ring.snapshot(2 * TICK, 15).unwrap();
        // Simulate older exports filling the rest of the budget without
        // allocating the full budget in this test.
        let occupied = ring.snapshot_limit() - ring.reserved.load(Ordering::Acquire);
        ring.reserved.fetch_add(occupied, Ordering::AcqRel);
        let mut burst = segment(15);
        burst.audio[0]
            .add_aac(15 * 48000 + 47 * 1024, &[4; 4096])
            .unwrap();
        ring.push(burst, false).unwrap();
        let (first, end) = ring.range();
        assert_eq!(end, 16 * TICK);
        assert_eq!(first, 0);
        assert!(ring.snapshot(end, 15).is_err());
        assert!(ring.reserved.load(Ordering::Acquire) <= ring.limit);
        assert_eq!(pinned[0].read(2 * TICK).unwrap().audio[0].data[0], 1);
        drop(pinned);
        ring.push(segment(16), false).unwrap();
        let (first, end) = ring.range();
        assert!(first > 3 * TICK && end - first < 15 * TICK);
        assert_eq!(ring.snapshot(end, 15).unwrap()[0].start(), first);
        ring.reserved.fetch_sub(occupied, Ordering::AcqRel);
        for n in 17..=31 {
            ring.push(segment(n), false).unwrap();
        }
        assert_eq!(ring.snapshot(32 * TICK, 15).unwrap().len(), 15);
    }
    #[test]
    fn memory_pressure_trims_only_the_oldest_history_and_then_refills() {
        let mut ring = Ring::new(15);
        for n in 0..15 {
            ring.push_with_pressure(segment(n), false, false).unwrap();
        }
        let mut encoded = segment(15);
        encoded.video.data.resize(MIB, 1);
        // Model already committed packets while keeping the fixture small.
        let simulated = 80 * MIB;
        ring.reserved.fetch_add(simulated, Ordering::AcqRel);
        ring.push_with_pressure(encoded, true, false).unwrap();
        assert_eq!(ring.range(), (15 * TICK, 16 * TICK));
        ring.reserved.fetch_sub(simulated, Ordering::AcqRel);
        for n in 16..32 {
            ring.push_with_pressure(segment(n), false, false).unwrap();
        }
        let clip = ring.snapshot(32 * TICK, 15).unwrap();
        assert_eq!(clip.len(), 15);
        assert_eq!(clip[0].start(), 17 * TICK);
        let counter = ring.counter();
        drop(clip);
        drop(ring);
        assert_eq!(counter.load(Ordering::Acquire), 0);
    }

    #[test]
    fn a_save_in_progress_gets_the_history_shown_at_keypress_before_soft_trimming() {
        let mut ring = Ring::new(15);
        for n in 0..15 {
            ring.push_with_pressure(segment(n), false, false).unwrap();
        }
        let simulated = 80 * MIB;
        ring.reserved.fetch_add(simulated, Ordering::AcqRel);
        let end = 15 * TICK + TICK / 2;
        ring.push_with_pressure(segment(15), true, true).unwrap();
        let clip = ring.snapshot(end, 15).unwrap();
        assert_eq!(clip[0].start(), 0);
        assert!(ring.reserved.load(Ordering::Acquire) <= ring.limit);
        drop(clip);
        ring.push_with_pressure(segment(16), true, false).unwrap();
        assert!(ring.range().0 > 0);
        ring.reserved.fetch_sub(simulated, Ordering::AcqRel);
    }

    #[test]
    fn full_length_at_one_second_cadence() {
        let mut ring = Ring::new(1200);
        for n in 0..1310 {
            ring.push(segment(n), false).unwrap();
        }
        let parts = ring.snapshot(1310 * TICK, 1200).unwrap();
        assert_eq!(parts.len(), 1200);
        assert_eq!(parts[0].start(), 110 * TICK);
    }
}
