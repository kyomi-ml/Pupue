//! Optional local speech process. The parent sends a single rule via an
//! inherited pipe. Only ready and match signals come back. No dictation,
//! waveform or text from a recognizer crosses this boundary.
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

#[cfg(test)]
mod tests {
    use super::*;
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
