//! RTMP and RTMPS publisher. The only TLS connector uses the OS trust store
//! and checks the requested host. No stream key is sent before negotiation.
use super::{Description, Endpoint, Unit};
use anyhow::{bail, ensure, Context, Result};
use bytes::Bytes;
use rml_rtmp::{
    handshake::{Handshake, HandshakeProcessResult, PeerType},
    sessions::{
        ClientSession, ClientSessionConfig, ClientSessionEvent as Event,
        ClientSessionResult as Reply, PublishRequestType, StreamMetadata,
    },
    time::RtmpTimestamp,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};

trait Pipe: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Pipe for T {}
pub(super) struct Publisher {
    io: Box<dyn Pipe>,
    session: ClientSession,
    ready: bool,
    audio: bool,
    buffer: [u8; 8192],
}
async fn handshake(io: &mut dyn Pipe) -> Result<Vec<u8>> {
    let mut challenge = Handshake::new(PeerType::Client);
    io.write_all(&challenge.generate_outbound_p0_and_p1()?)
        .await?;
    let mut buffer = [0; 4096];
    loop {
        let n = io.read(&mut buffer).await?;
        ensure!(n != 0, "RTMP handshake terminated");
        match challenge.process_bytes(&buffer[..n])? {
            HandshakeProcessResult::InProgress { response_bytes } => {
                io.write_all(&response_bytes).await?
            }
            HandshakeProcessResult::Completed {
                response_bytes,
                remaining_bytes,
            } => {
                io.write_all(&response_bytes).await?;
                return Ok(remaining_bytes);
            }
        }
    }
}
impl Publisher {
    pub async fn connect(endpoint: &Endpoint, desc: &Description) -> Result<Self> {
        let tls = endpoint
            .tls
            .then(native_tls::TlsConnector::new)
            .transpose()?;
        Self::open(endpoint, desc, tls).await
    }
    async fn open(
        endpoint: &Endpoint,
        desc: &Description,
        tls: Option<native_tls::TlsConnector>,
    ) -> Result<Self> {
        ensure!(
            tls.is_some() == endpoint.tls,
            "Unexpected TLS configuration"
        );
        let socket = TcpStream::connect((endpoint.host.as_str(), endpoint.port)).await?;
        socket.set_nodelay(true)?;
        let mut io: Box<dyn Pipe> = match tls {
            Some(connector) => Box::new(
                tokio_native_tls::TlsConnector::from(connector)
                    .connect(&endpoint.host, socket)
                    .await?,
            ),
            None => Box::new(socket),
        };
        let remaining = handshake(io.as_mut()).await?;
        let mut config = ClientSessionConfig::new();
        config.tc_url = Some(endpoint.address.clone());
        config.flash_version = "FMLE/3.0 (compatible; Silune)".into();
        let (session, initial) = ClientSession::new(config)?;
        let mut p = Self {
            session,
            io,
            ready: false,
            audio: desc.audio,
            buffer: [0; 8192],
        };
        for msg in initial {
            p.write(msg).await?;
        }
        let connect = p.session.request_connection(endpoint.app.clone())?;
        p.write(connect).await?;
        if !remaining.is_empty() {
            let msgs = p.session.handle_input(&remaining)?;
            p.respond(msgs, Some(&endpoint.key)).await?;
        }
        let mut bytes = 0;
        while !p.ready {
            bytes += p.read(Some(&endpoint.key)).await?;
            ensure!(bytes < 512 * 1024, "Unexpected RTMP negotiation size");
        }
        let mut info = StreamMetadata::new();
        info.encoder = Some("Silune".into());
        info.video_width = Some(desc.video.width);
        info.video_height = Some(desc.video.height);
        info.video_codec_id = Some(7);
        info.video_frame_rate = Some(desc.video.fps as f32);
        info.video_bitrate_kbps = Some(desc.video.kbps);
        if desc.audio {
            info.audio_codec_id = Some(10);
            info.audio_sample_rate = Some(crate::video::RATE);
            info.audio_channels = Some(2);
            info.audio_is_stereo = Some(true);
            info.audio_bitrate_kbps = Some(160);
        }
        let reply = p.session.publish_metadata(&info)?;
        p.write(reply).await?;
        Ok(p)
    }
    async fn write(&mut self, reply: Reply) -> Result<usize> {
        if let Reply::OutboundResponse(packet) = reply {
            self.io.write_all(&packet.bytes).await?;
            Ok(packet.bytes.len())
        } else {
            bail!("No outbound RTMP packet")
        }
    }
    async fn respond(&mut self, msgs: Vec<Reply>, key: Option<&str>) -> Result<()> {
        for msg in msgs {
            match msg {
                Reply::OutboundResponse(_) => {
                    self.write(msg).await?;
                }
                Reply::RaisedEvent(Event::ConnectionRequestAccepted) => {
                    let key = key.context("Unexpected repeat RTMP connect")?;
                    let msg = self
                        .session
                        .request_publishing(key.into(), PublishRequestType::Live)?;
                    self.write(msg).await?;
                }
                Reply::RaisedEvent(Event::PublishRequestAccepted) => self.ready = true,
                Reply::RaisedEvent(Event::ConnectionRequestRejected { .. }) => {
                    bail!("RTMP connect refused")
                }
                Reply::RaisedEvent(Event::UnhandleableOnStatusCode { code })
                    if code.contains("Error")
                        || code.contains("Failed")
                        || code.contains("BadName")
                        || code.contains("Denied")
                        || code.contains("Closed") =>
                {
                    bail!("RTMP publish refused")
                }
                _ => {}
            }
        }
        Ok(())
    }
    async fn read(&mut self, key: Option<&str>) -> Result<usize> {
        let n = self.io.read(&mut self.buffer).await?;
        ensure!(n > 0, "RTMP connection lost");
        let msgs = self.session.handle_input(&self.buffer[..n])?;
        self.respond(msgs, key).await?;
        Ok(n)
    }
    pub async fn incoming(&mut self) -> Result<usize> {
        // Only this cancellation-safe read races the media receiver.
        let n = self.io.read(&mut self.buffer).await?;
        ensure!(n != 0, "Disconnected");
        Ok(n)
    }
    pub async fn respond_to_input(&mut self, n: usize) -> Result<()> {
        let msgs = self.session.handle_input(&self.buffer[..n])?;
        self.respond(msgs, None).await
    }
    pub async fn send(&mut self, unit: &Unit, at: u64) -> Result<usize> {
        let stamp = RtmpTimestamp::new((at / 10_000) as u32);
        let mut sent = 0;
        if let Some(avc) = &unit.key {
            let mut cfg = vec![0x17, 0, 0, 0, 0];
            cfg.extend_from_slice(&avc.config());
            let packet = self
                .session
                .publish_video_data(Bytes::from(cfg), stamp, false)?;
            sent += self.write(packet).await?;
            if self.audio {
                // AudioSpecificConfig: AAC-LC, 48 kHz, stereo.
                let a = Bytes::from_static(&[0xaf, 0, 0x11, 0x90]);
                let packet = self.session.publish_audio_data(a, stamp, false)?;
                sent += self.write(packet).await?;
            }
        }
        let mut bytes = Vec::with_capacity(unit.data.len() + 5);
        let packet = if unit.audio {
            bytes.extend_from_slice(&[0xaf, 1]);
            bytes.extend_from_slice(&unit.data);
            self.session
                .publish_audio_data(bytes.into(), stamp, false)?
        } else {
            bytes.extend_from_slice(&[if unit.idr() { 0x17 } else { 0x27 }, 1, 0, 0, 0]);
            bytes.extend_from_slice(&unit.data);
            self.session
                .publish_video_data(bytes.into(), stamp, false)?
        };
        Ok(sent + self.write(packet).await?)
    }
    pub async fn finish(&mut self) -> Result<()> {
        for event in self.session.stop_publishing()? {
            if let Reply::OutboundResponse(_) = event {
                self.write(event).await?;
            }
        }
        self.io.shutdown().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        live::Destination,
        mf::MediaRuntime,
        mp4::{Format, Fragment},
        mux::Sink,
        session::{self, Pipeline},
        video::{Acceleration, Video},
    };
    use std::{sync::Arc, time::Duration};
    #[derive(Default)]
    struct Capture {
        config: Option<Format>,
        parts: Vec<Fragment>,
    }
    impl Sink for Capture {
        fn init(&mut self, config: &Format) -> Result<()> {
            self.config = Some(config.clone());
            Ok(())
        }
        fn fragment(&mut self, part: Fragment) -> Result<()> {
            self.parts.push(part);
            Ok(())
        }
        fn finish(&mut self) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    #[ignore = "Run through scripts/test_studio_tls.py. No changes to Windows trust."]
    fn isolated_rtmps() -> Result<()> {
        let port = std::env::var("SILUNE_TLS_PORT")?.parse::<u16>()?;
        let root =
            std::fs::read(std::env::var_os("SILUNE_TLS_CERT").context("Missing ephemeral root")?)?;
        let trusted = native_tls::TlsConnector::builder()
            .add_root_certificate(native_tls::Certificate::from_der(&root)?)
            .build()?;
        let _runtime = MediaRuntime::start()?;
        let video = Video {
            width: 640,
            height: 360,
            fps: 30,
            kbps: 3000,
            encoder: Acceleration::Software,
        };
        let movie = session::reference(Pipeline::create(video, None)?, 3, 0, Capture::default())?;
        let header = Arc::new(
            movie
                .config
                .context("No video")?
                .decoder
                .avc()
                .context("Expected H.264")?
                .clone(),
        );
        let desc = Description {
            video,
            audio: false,
        };
        let server: Destination = serde_json::from_value(serde_json::json!({
            "address":format!("rtmps://localhost:{port}/live"),"key":"fixture"
        }))?;
        let endpoint = server.endpoint()?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(30), async {
                    assert!(
                        Publisher::connect(&endpoint, &desc).await.is_err(),
                        "Trusted an unknown issuer"
                    );
                    assert!(
                        Publisher::open(&endpoint, &desc, Some(trusted.clone()))
                            .await
                            .is_err(),
                        "Accepted a different host"
                    );
                    let mut connection = Publisher::open(&endpoint, &desc, Some(trusted)).await?;
                    for part in movie.parts {
                        let mut at = part.video.base;
                        let mut offset = 0;
                        for (size, duration) in part.video.sizes.iter().zip(part.video.durations) {
                            let end = offset + *size as usize;
                            let unit = Unit {
                                tick: at,
                                audio: false,
                                key: (offset == 0).then(|| header.clone()),
                                data: part.video.data[offset..end].to_vec(),
                            };
                            connection.send(&unit, at).await?;
                            offset = end;
                            at += u64::from(duration);
                        }
                    }
                    connection.finish().await
                })
                .await?
            })
    }
}
