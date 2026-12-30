//! Local speech companion. A non-empty phrase enables the opt-in live marker.
//! A zero tag selects offline clip dictation from finite PCM only.
use anyhow::{ensure, Context, Result};
use std::{
    io::{Read, Write},
    process::ChildStdin,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{w, IUnknown, Interface, PCWSTR},
    Win32::{
        Media::Speech::*,
        System::{Com::*, Threading::WaitForSingleObject},
    },
};
pub const ARG: &str = "--studio-speech-v1";
const READY: u8 = 1;
const MATCH: u8 = 2;
fn validate(phrase: &str) -> Result<()> {
    ensure!(
        (2..=6).contains(&phrase.split_whitespace().count())
            && phrase.len() <= 160
            && phrase.chars().all(|c| c.is_alphabetic() || c == ' '),
        "Use a phrase of two to six words with letters and spaces"
    );
    Ok(())
}
pub(crate) struct Listener {
    _stdin: ChildStdin,
    _child: crate::companion::Companion,
    signals: Receiver<u8>,
    start: Instant,
    pub ready: bool,
}
impl Listener {
    pub fn start(phrase: &str) -> Result<Self> {
        validate(phrase)?;
        let (child, mut stdin, mut output) = crate::companion::Companion::spawn(ARG)?;
        let (tx, signals) = mpsc::sync_channel(2);
        thread::Builder::new()
            .name("silune-voice".into())
            .spawn(move || {
                let mut msg = [0];
                while output.read_exact(&mut msg).is_ok() {
                    if matches!(
                        tx.try_send(msg[0]),
                        Err(mpsc::TrySendError::Disconnected(_))
                    ) {
                        break;
                    }
                }
            })?;
        stdin.write_all(&[phrase.len() as u8])?;
        stdin.write_all(phrase.as_bytes())?;
        Ok(Self {
            _stdin: stdin,
            _child: child,
            signals,
            start: Instant::now(),
            ready: false,
        })
    }
    pub fn poll(&mut self) -> Result<bool> {
        if !self.ready && self.start.elapsed() > Duration::from_secs(8) {
            anyhow::bail!("Speech startup timed out")
        }
        let mut fired = false;
        loop {
            match self.signals.try_recv() {
                Ok(READY) => self.ready = true,
                Ok(MATCH) if self.ready => fired = true,
                Err(TryRecvError::Empty) => return Ok(fired),
                _ => anyhow::bail!("Local voice control unavailable"),
            }
        }
    }
}
fn token(category_id: PCWSTR) -> Result<ISpObjectToken> {
    // SAFETY: this worker owns a COM apartment. The token ID is copied
    // synchronously and the allocated string is freed on either result.
    unsafe {
        let category: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_INPROC_SERVER)?;
        category.SetId(category_id, false)?;
        if let Ok(id) = category.GetDefaultTokenId() {
            let tok =
                CoCreateInstance::<_, ISpObjectToken>(&SpObjectToken, None, CLSCTX_INPROC_SERVER)
                    .and_then(|tok| tok.SetId(PCWSTR::null(), PCWSTR(id.0), false).map(|_| tok));
            CoTaskMemFree(Some(id.0.cast()));
            if let Ok(tok) = tok {
                return Ok(tok);
            }
        }
        let list = category.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
        let mut item = None;
        list.Next(1, &mut item, None)?;
        item.context("No supported local speech component")
    }
}

fn match_event(ev: SPEVENT) -> bool {
    let id = ev._bitfield & 0xffff;
    let kind = ev._bitfield >> 16;
    if ev.lParam.0 == 0 {
        return false;
    }
    // SAFETY: GetEvents transfers one reference for token/object events and
    // one CoTaskMem buffer for string/pointer events (SpClearEvent). Only a
    // recognition event is queried for the phrase. No pointer is retained.
    unsafe {
        if kind == SPET_LPARAM_IS_OBJECT.0 || kind == SPET_LPARAM_IS_TOKEN.0 {
            let object = IUnknown::from_raw(ev.lParam.0 as _);
            if id == SPEI_RECOGNITION.0 {
                if let Ok(p) = object.cast::<ISpRecoResult>().and_then(|r| r.GetPhrase()) {
                    if !p.is_null() {
                        let rule = &(*p).Base.Rule;
                        let ok =
                            (*p).Base.ullGrammarID == 1 && rule.ulId == 1 && rule.Confidence >= 0;
                        CoTaskMemFree(Some(p.cast()));
                        return ok;
                    }
                }
            }
        } else if kind == SPET_LPARAM_IS_POINTER.0 || kind == SPET_LPARAM_IS_STRING.0 {
            CoTaskMemFree(Some(ev.lParam.0 as _));
        }
    }
    false
}
fn listen(phrase: &str, exit: Receiver<()>) -> Result<()> {
    let recognizer = token(SPCAT_RECOGNIZERS)?;
    let input = token(SPCAT_AUDIOIN)?;
    let phrase = windows::core::HSTRING::from(phrase);
    // SAFETY: all SAPI objects remain on this MTA, and the notification
    // event belongs to the context. The grammar uses one dynamic top-level
    // rule only. The recognizer never enables dictation or a shared profile.
    unsafe {
        let engine: ISpRecognizer =
            CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER)?;
        engine.SetRecognizer(&recognizer)?;
        engine.SetInput(&input, true)?;
        let ctx = engine.CreateRecoContext()?;
        ctx.SetNotifyWin32Event()?;
        let mask = (1u64 << SPEI_RESERVED1.0)
            | (1u64 << SPEI_RESERVED2.0)
            | (1u64 << SPEI_RECOGNITION.0)
            | (1u64 << SPEI_END_SR_STREAM.0);
        ctx.SetInterest(mask, mask)?;
        let grammar = ctx.CreateGrammar(1)?;
        grammar.ResetGrammar(0)?;
        let mut first = SPSTATEHANDLE::default();
        grammar.GetRule(
            w!("Clip"),
            1,
            (SPRAF_TopLevel.0 | SPRAF_Dynamic.0) as u32,
            true,
            &mut first,
        )?;
        grammar.AddWordTransition(
            first,
            SPSTATEHANDLE::default(),
            &phrase,
            w!(" "),
            SPWT_LEXICAL,
            1.,
            std::ptr::null(),
        )?;
        grammar.Commit(0)?;
        grammar.SetRuleIdState(1, SPRS_ACTIVE)?;
        engine.SetRecoState(SPRST_ACTIVE)?;
        let mut out = std::io::stdout().lock();
        out.write_all(&[READY])?;
        out.flush()?;
        let handle = ctx.GetNotifyEventHandle();
        while matches!(exit.try_recv(), Err(TryRecvError::Empty)) {
            use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
            match WaitForSingleObject(handle, 60) {
                WAIT_TIMEOUT => continue,
                WAIT_OBJECT_0 => (),
                _ => anyhow::bail!("Speech input stopped"),
            }
            for _ in 0..32 {
                let mut event = SPEVENT::default();
                let mut count = 0;
                ctx.GetEvents(1, &mut event, &mut count)?;
                if count == 0 {
                    break;
                }
                let ended = (event._bitfield & 0xffff) == SPEI_END_SR_STREAM.0;
                if match_event(event) {
                    out.write_all(&[MATCH])?;
                    out.flush()?;
                }
                ensure!(!ended, "Microphone disconnected");
            }
        }
        engine.SetRecoState(SPRST_INACTIVE_WITH_PURGE)?;
    }
    Ok(())
}
pub fn serve() -> Result<()> {
    let mut size = [0];
    std::io::stdin().read_exact(&mut size)?;
    if size[0] == 0 {
        return serve_clip();
    }
    ensure!(size[0] <= 160, "Invalid rule");
    let mut bytes = vec![0; size[0] as usize];
    std::io::stdin().read_exact(&mut bytes)?;
    let phrase = std::str::from_utf8(&bytes)?;
    validate(phrase)?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("silune-speech-stop".into())
        .spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0]);
            let _ = tx.send(());
        })?;
    let _runtime = crate::mf::MediaRuntime::start()?;
    listen(phrase, rx)
}

pub(crate) const MAX_CLIP_MS: u64 = 180_000;
const MAX_PCM: usize = MAX_CLIP_MS as usize * 32;
const MAX_REPLY: usize = 512 * 1024;
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Line {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

/// Returns None when no local dictation engine is installed. The job owns the
/// recognizer lifetime, even if a third-party speech engine stops responding.
pub(crate) fn transcribe(
    pcm: Vec<u8>,
    canceled: &std::sync::atomic::AtomicBool,
) -> Result<Option<Vec<Line>>> {
    use std::sync::atomic::Ordering;
    ensure!(
        !pcm.is_empty() && pcm.len() <= MAX_PCM && pcm.len() % 2 == 0,
        "Invalid clip"
    );
    ensure!(!canceled.load(Ordering::Acquire), "Canceled");
    #[cfg(test)]
    let exe = std::path::PathBuf::from(
        std::env::var_os("SILUNE_STAGE_FIXTURE").context("Select a media worker")?,
    );
    #[cfg(not(test))]
    let exe = std::env::current_exe()?;
    let (_job, mut input, output) = crate::companion::Companion::at(&exe, ARG)?;
    let limit = Duration::from_secs(15 + pcm.len() as u64 / 16_000);
    let io = thread::Builder::new()
        .name("silune-clip-pipe".into())
        .spawn(move || -> Result<_> {
            input.write_all(&[0])?;
            input.write_all(&(pcm.len() as u32).to_le_bytes())?;
            input.write_all(&pcm)?;
            drop(pcm);
            drop(input);
            let mut bytes = Vec::new();
            output.take(MAX_REPLY as u64 + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= MAX_REPLY, "Too many recognition results");
            Ok(serde_json::from_slice::<Option<Vec<Line>>>(&bytes)?)
        })?;
    let start = Instant::now();
    while !io.is_finished() {
        ensure!(!canceled.load(Ordering::Acquire), "Canceled");
        ensure!(start.elapsed() < limit, "Speech timeout");
        thread::sleep(Duration::from_millis(40));
    }
    io.join()
        .map_err(|_| anyhow::anyhow!("Speech process ended"))?
}

fn serve_clip() -> Result<()> {
    let mut len = [0; 4];
    let mut input = std::io::stdin().lock();
    input.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    ensure!(
        (2..=MAX_PCM).contains(&n) && n % 2 == 0,
        "Invalid PCM length"
    );
    let mut pcm = vec![0; n];
    input.read_exact(&mut pcm)?;
    let _runtime = crate::mf::MediaRuntime::start()?;
    let result = match token(SPCAT_RECOGNIZERS) {
        Ok(recognizer) => Some(dictate(&pcm, &recognizer)?),
        Err(_) => None,
    };
    let reply = serde_json::to_vec(&result)?;
    ensure!(reply.len() <= MAX_REPLY, "Too many recognition results");
    std::io::stdout().write_all(&reply)?;
    Ok(())
}

// SPDFID_WaveFormatEx from the Windows SDK's static sapi.lib (sapi.h).
const WAVE_FORMAT: windows::core::GUID =
    windows::core::GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

fn clip_stream(pcm: &[u8]) -> Result<ISpStream> {
    use windows::Win32::{
        Foundation::HGLOBAL, Media::Audio::WAVEFORMATEX,
        System::Com::StructuredStorage::CreateStreamOnHGlobal,
    };
    ensure!(
        (2..=MAX_PCM).contains(&pcm.len()) && pcm.len() % 2 == 0,
        "Invalid PCM length"
    );
    // SAFETY: the source stream owns its HGLOBAL. SetBaseStream copies the PCM
    // format and holds the stream through recognition. All interfaces stay in
    // this worker's MTA. Only this memory stream can supply audio.
    unsafe {
        let data = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let mut written = 0;
        data.Write(pcm.as_ptr().cast(), pcm.len() as u32, Some(&mut written))
            .ok()?;
        ensure!(written as usize == pcm.len(), "Incomplete speech input");
        data.Seek(0, STREAM_SEEK_SET, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: 16000,
            nAvgBytesPerSec: 32000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_INPROC_SERVER)?;
        stream.SetBaseStream(&data, &WAVE_FORMAT, &format)?;
        Ok(stream)
    }
}

fn dictate(pcm: &[u8], recognizer: &ISpObjectToken) -> Result<Vec<Line>> {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    let stream = clip_stream(pcm)?;
    let mut lines = Vec::new();
    // SAFETY: this worker owns the COM apartment, the context's event stays
    // valid for the wait loop and the recognizer has only the PCM input.
    unsafe {
        let engine: ISpRecognizer =
            CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER)?;
        engine.SetRecognizer(recognizer)?;
        engine.SetInput(&stream, false)?;
        let ctx = engine.CreateRecoContext()?;
        ctx.SetNotifyWin32Event()?;
        let mask = (1u64 << SPEI_RESERVED1.0)
            | (1u64 << SPEI_RESERVED2.0)
            | (1u64 << SPEI_RECOGNITION.0)
            | (1u64 << SPEI_END_SR_STREAM.0);
        ctx.SetInterest(mask, mask)?;
        let grammar = ctx.CreateGrammar(1)?;
        grammar.LoadDictation(PCWSTR::null(), SPLO_STATIC)?;
        grammar.SetDictationState(SPRS_ACTIVE)?;
        engine.SetRecoState(SPRST_ACTIVE)?;
        let handle = ctx.GetNotifyEventHandle();
        loop {
            ensure!(
                WaitForSingleObject(handle, 30_000) == WAIT_OBJECT_0,
                "Speech stalled"
            );
            loop {
                let mut event = SPEVENT::default();
                let mut fetched = 0;
                ctx.GetEvents(1, &mut event, &mut fetched)?;
                if fetched == 0 {
                    break;
                }
                let id = event._bitfield & 0xffff;
                if id == SPEI_END_SR_STREAM.0 {
                    windows::core::HRESULT(event.lParam.0 as i32).ok()?;
                    return Ok(lines);
                }
                if id != SPEI_RECOGNITION.0
                    || event.lParam.0 == 0
                    || event._bitfield >> 16 != SPET_LPARAM_IS_OBJECT.0
                {
                    match_event(event);
                    continue;
                }
                // GetEvents transfers an object reference, and GetText returns
                // one CoTaskMem buffer that must also be freed on invalid UTF-16.
                let object = IUnknown::from_raw(event.lParam.0 as _);
                let result = object.cast::<ISpRecoResult>()?;
                let mut times = SPRECORESULTTIMES::default();
                result.GetResultTimes(&mut times)?;
                let mut text = windows::core::PWSTR::null();
                result.GetText(0, SPPR_ALL_ELEMENTS.0 as u32, true, &mut text, None)?;
                ensure!(!text.is_null(), "Missing recognition result");
                let decoded = text.to_string();
                CoTaskMemFree(Some(text.0.cast()));
                let text = decoded?;
                ensure!(text.len() <= 4096 && lines.len() < 1000, "Too much speech");
                lines.push(Line {
                    start: times.ullStart / 10_000,
                    end: times
                        .ullStart
                        .saturating_add(times.ullLength)
                        .div_ceil(10_000),
                    text,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clip_stream_roundtrips_bounded_pcm_without_an_audio_device() -> Result<()> {
        let _runtime = crate::mf::MediaRuntime::start()?;
        assert!(clip_stream(&[]).is_err());
        assert!(clip_stream(&[1, 2, 3]).is_err());
        let pcm: Vec<u8> = (0..640).map(|i| (i % 251) as u8).collect();
        let stream = clip_stream(&pcm)?;
        let mut read = 0;
        let mut bytes = vec![0u8; pcm.len() + 2];
        // SAFETY: the target has exactly the reported capacity and Read
        // borrows it only for this call. S_FALSE is normal at end of input.
        unsafe {
            stream
                .Read(
                    bytes.as_mut_ptr().cast(),
                    bytes.len() as u32,
                    Some(&mut read),
                )
                .ok()?;
        }
        assert_eq!(read as usize, pcm.len());
        assert_eq!(&bytes[..pcm.len()], pcm.as_slice());
        Ok(())
    }
    #[test]
    fn only_a_bounded_phrase_is_allowed() {
        for value in ["сохранить момент", "save this clip", "録画 保存"] {
            assert!(validate(value).is_ok())
        }
        for value in [
            "",
            "hi",
            "hi\nthere",
            "$1 turn on",
            "one two three four five six seven",
        ] {
            assert!(validate(value).is_err())
        }
    }
    #[test]
    fn probe_recognizer_without_opening_an_input_or_downloading_models() {
        let _runtime = crate::mf::MediaRuntime::start().unwrap();
        println!(
            "Local SAPI recognizer available: {}",
            token(SPCAT_RECOGNIZERS).is_ok()
        );
    }
}
