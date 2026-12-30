//! Network I/O is owned by a cancellable, single-thread Tokio runtime. A slow
//! connection cannot hold a media clock lock or accumulate raw frames.
use super::{metrics::*, rtmp::Publisher, transport::Transport, Description, Endpoint, Unit};
use anyhow::{bail, Context, Result};
use std::sync::{
    atomic::Ordering::{Acquire, Relaxed, Release},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::{
    sync::{mpsc, oneshot},
    time::{sleep, timeout},
};

const LIMIT: usize = 8 * 1024 * 1024;
const SEND_LIMIT: Duration = Duration::from_secs(3);
struct Queued {
    unit: Unit,
    stats: Arc<Metrics>,
    generation: u64,
    queued: Instant,
}
impl Drop for Queued {
    fn drop(&mut self) {
        self.stats.buffered.fetch_sub(self.unit.data.len(), Relaxed);
    }
}
pub(super) struct Link {
    pub stats: Arc<Metrics>,
    tx: Option<mpsc::Sender<Queued>>,
    cancel: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
    epoch: u64,
    need_key: bool,
}
impl Link {
    pub fn spawn(endpoint: Endpoint, desc: Description, reconnect: bool) -> Result<Self> {
        let (tx, rx) = mpsc::channel(128);
        let (cancel, halt) = oneshot::channel();
        let stats = Arc::<Metrics>::default();
        let data = Arc::clone(&stats);
        let task = thread::Builder::new()
            .name("silune-uplink".into())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => {
                        rt.block_on(async {
                            tokio::select! {
                                biased;
                                _=halt=>{},
                                _=run(&endpoint,desc,reconnect,&data,rx)=>{}
                            }
                        });
                        rt.shutdown_timeout(Duration::from_millis(100));
                    }
                    Err(_) => {
                        data.reason.store(4, Relaxed);
                        data.state.store(FAILED, Release);
                    }
                }
            })?;
        Ok(Self {
            stats,
            tx: Some(tx),
            cancel: Some(cancel),
            task: Some(task),
            epoch: 0,
            need_key: true,
        })
    }
    pub fn ready(&self) -> bool {
        matches!(self.stats.state.load(Acquire), READY | SENDING)
    }
    pub fn want_key(&self) -> bool {
        self.ready() && (self.need_key || self.epoch != self.stats.generation.load(Acquire))
    }
    pub fn submit(&mut self, unit: Unit) {
        let generation = self.stats.generation.load(Acquire);
        if self.epoch != generation {
            self.epoch = generation;
            self.need_key = true;
        }
        if !self.ready() || (self.need_key && !unit.idr()) {
            if !unit.audio && self.ready() {
                self.stats.discard(true);
            }
            return;
        }
        let bytes = unit.data.len();
        let video = !unit.audio;
        if let Some(tx) = &self.tx {
            if bytes <= LIMIT && self.stats.buffered.load(Relaxed) <= LIMIT - bytes {
                self.stats.buffered.fetch_add(bytes, Relaxed);
                if tx
                    .try_send(Queued {
                        unit,
                        generation,
                        stats: self.stats.clone(),
                        queued: Instant::now(),
                    })
                    .is_ok()
                {
                    if video {
                        self.need_key = false;
                    }
                    return;
                }
            }
        }
        self.stats.stress.fetch_add(1, Relaxed);
        self.stats.discard(video);
        self.need_key = true;
    }
    pub fn finish(&mut self, drain: bool) {
        self.tx.take();
        if let Some(task) = self.task.take() {
            if drain {
                let until = Instant::now() + Duration::from_millis(1200);
                while !task.is_finished() && Instant::now() < until {
                    thread::sleep(Duration::from_millis(5));
                }
            }
            if let Some(cancel) = self.cancel.take() {
                let _ = cancel.send(());
            }
            let _ = task.join();
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.finish(false);
    }
}
enum Route {
    Rtmp(Box<Publisher>),
    Srt(Box<Transport>),
}
impl Route {
    async fn connect(target: &Endpoint, meta: &Description) -> Result<Self> {
        if !target.srt {
            return Ok(Self::Rtmp(Box::new(
                Publisher::connect(target, meta).await?,
            )));
        }
        let mut builder = srt_tokio::SrtSocket::builder()
            .latency(Duration::from_millis(u64::from(target.latency_ms)));
        if !target.passphrase.is_empty() {
            // The constructor has already validated a 10..=79 byte passphrase.
            builder = builder.encryption(32, target.passphrase.clone());
        }
        let address = tokio::net::lookup_host((target.host.as_str(), target.port))
            .await?
            .next()
            .context("SRT host unavailable")?;
        let socket = builder
            .call(
                address,
                (!target.key.is_empty()).then_some(target.key.as_str()),
            )
            .await?;
        Ok(Self::Srt(Box::new(Transport::new(socket, meta.audio))))
    }
    async fn incoming(&mut self) -> Result<usize> {
        match self {
            Self::Rtmp(r) => r.incoming().await,
            Self::Srt(_) => std::future::pending().await,
        }
    }
    async fn handle(&mut self, n: usize) -> Result<()> {
        if let Self::Rtmp(c) = self {
            c.respond_to_input(n).await?;
        }
        Ok(())
    }
    async fn write(&mut self, u: &Unit, t: u64) -> Result<usize> {
        match self {
            Self::Rtmp(c) => c.send(u, t).await,
            Self::Srt(c) => c.send(u, t).await,
        }
    }
    async fn finish(&mut self) {
        match self {
            Self::Rtmp(c) => {
                let _ = c.finish().await;
            }
            Self::Srt(t) => {
                let _ = t.socket.close_and_finish().await;
            }
        }
    }
}
async fn pump(route: &mut Route, m: &Metrics, rx: &mut mpsc::Receiver<Queued>) -> Result<()> {
    let epoch = m.generation.fetch_add(1, Release) + 1;
    m.state.store(READY, Release);
    let mut origin = None;
    let mut measure = Instant::now();
    let mut window = 0u64;
    let (mut drop_count, mut repeat_count) = (0, 0);
    loop {
        let item = tokio::select! {
            input=route.incoming()=>{
                timeout(SEND_LIMIT,route.handle(input?)).await??;
                continue;
            }
            packet=rx.recv()=>match packet{
                None=>{let _=timeout(Duration::from_millis(850),route.finish()).await;return Ok(());}
                Some(q)=>q,
            },
        };
        let unit = &item.unit;
        if item.generation != epoch || origin.is_none() && !unit.idr() {
            continue;
        }
        if item.queued.elapsed() > Duration::from_secs(2) {
            m.discard(!unit.audio);
            bail!("Publish latency budget exceeded");
        }
        let first = *origin.get_or_insert(unit.tick);
        if unit.tick < first {
            continue;
        }
        let size = timeout(SEND_LIMIT, route.write(unit, unit.tick - first)).await?? as u64;
        if m.state.load(Relaxed) != SENDING {
            m.reason.store(0, Relaxed);
            m.state.store(SENDING, Release);
        }
        m.bytes.fetch_add(size, Relaxed);
        m.sent.fetch_add(1, Relaxed);
        if !unit.audio {
            m.frames.fetch_add(1, Relaxed);
        }
        window += size;
        if measure.elapsed() >= Duration::from_secs(1) {
            m.kbps.store(
                (window as f64 * 0.008 / measure.elapsed().as_secs_f64()) as u64,
                Relaxed,
            );
            let mut pressure = item.queued.elapsed() >= Duration::from_millis(250);
            if let Route::Srt(t) = route {
                let s = t.socket.statistics_snapshot();
                let losses = s.tx_dropped_data.saturating_sub(drop_count);
                pressure |= losses > 0;
                m.srt_dropped.fetch_add(losses, Relaxed);
                drop_count = s.tx_dropped_data;
                m.retransmits
                    .fetch_add(s.tx_retransmit_data.saturating_sub(repeat_count), Relaxed);
                repeat_count = s.tx_retransmit_data;
                m.rtt.store(s.tx_average_rtt.as_millis() as u64, Relaxed);
            }
            if pressure {
                m.stress.fetch_add(1, Relaxed);
            }
            measure = Instant::now();
            window = 0;
        }
    }
}
async fn run(
    endpoint: &Endpoint,
    desc: Description,
    reconnect: bool,
    m: &Metrics,
    mut rx: mpsc::Receiver<Queued>,
) {
    let mut delay = 1u64;
    while !rx.is_closed() {
        m.state.store(CONNECT, Release);
        let reason = match timeout(Duration::from_secs(10), Route::connect(endpoint, &desc)).await {
            Ok(Ok(mut route)) => {
                let before = m.frames.load(Relaxed);
                if pump(&mut route, m, &mut rx).await.is_ok() {
                    return;
                }
                if m.frames.load(Relaxed) > before {
                    delay = 1;
                }
                m.stress.fetch_add(1, Relaxed);
                2
            }
            Ok(Err(_)) => 1,
            Err(_) => 3,
        };
        m.reason.store(reason, Relaxed);
        m.kbps.store(0, Relaxed);
        if !reconnect {
            m.state.store(FAILED, Release);
            return;
        }
        m.state.store(BACKOFF, Release);
        m.retries.fetch_add(1, Relaxed);
        while let Ok(queued) = rx.try_recv() {
            m.discard(!queued.unit.audio);
        }
        let jitter = u64::from(rand::random::<u8>());
        sleep(Duration::from_millis(delay * 1000 + jitter)).await;
        delay = (delay * 2).min(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avc::Parameters;
    fn unit(bytes: usize, key: bool, audio: bool) -> Unit {
        Unit {
            tick: 42,
            audio,
            key: key.then(|| {
                Arc::new(Parameters {
                    sps: vec![0; 4],
                    pps: vec![0; 4],
                })
            }),
            data: vec![0; bytes],
        }
    }
    fn connected(slots: usize) -> (Link, mpsc::Receiver<Queued>) {
        let (tx, rx) = mpsc::channel(slots);
        let stats = Arc::<Metrics>::default();
        stats.state.store(READY, Release);
        stats.generation.store(1, Release);
        (
            Link {
                stats,
                tx: Some(tx),
                cancel: None,
                task: None,
                epoch: 0,
                need_key: true,
            },
            rx,
        )
    }
    #[test]
    fn backpressure_releases_bytes_and_waits_for_a_decodable_picture() {
        let (mut sender, mut rx) = connected(2);
        sender.submit(unit(10, true, false));
        sender.submit(unit(2, false, true));
        assert_eq!(sender.stats.buffered.load(Relaxed), 12);
        sender.submit(unit(17, false, false));
        assert!(sender.want_key());
        assert_eq!(sender.stats.buffered.load(Relaxed), 12);
        drop(rx.try_recv().unwrap());
        drop(rx.try_recv().unwrap());
        assert_eq!(sender.stats.buffered.load(Relaxed), 0);
        sender.submit(unit(22, false, true));
        sender.submit(unit(51, false, false));
        assert!(rx.try_recv().is_err());
        sender.submit(unit(212, true, false));
        let next = rx.try_recv().unwrap();
        assert!(next.unit.idr());
        assert_eq!(next.generation, 1);
        sender.stats.generation.store(2, Release);
        assert!(sender.want_key());
        sender.submit(unit(52, false, false));
        assert!(rx.try_recv().is_err());
        drop(next);
        sender.submit(unit(411, true, false));
        assert_eq!(rx.try_recv().unwrap().generation, 2);
        assert_eq!(sender.stats.buffered.load(Relaxed), 0);
    }
    #[test]
    fn queue_stays_within_the_byte_budget_even_with_free_slots() {
        let (mut sender, rx) = connected(128);
        sender.submit(unit(LIMIT, true, false));
        sender.submit(unit(1, false, false));
        assert_eq!(sender.stats.buffered.load(Relaxed), LIMIT);
        assert_eq!(sender.stats.stress.load(Relaxed), 1);
        assert!(sender.want_key());
        drop(rx);
        assert_eq!(sender.stats.buffered.load(Relaxed), 0);
        sender.submit(unit(10, true, false));
        assert_eq!(sender.stats.buffered.load(Relaxed), 0);
    }
}
