//! Turning what is said into text, with the speech recognition of Windows. The microphone is on only between `listen` and the
//! end, and nothing is kept of the sound.
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;
use windows::core::{Result, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Globalization::Language;
use windows::Media::SpeechRecognition::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// What it may be so far.
    Maybe(String),
    /// What it is. The next words come after it.
    Surely(String),
    /// Nothing comes any more, and why, if that was not to be.
    Over(Option<Trouble>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The user has not allowed Windows to recognise speech.
    Speech,
    /// Or programs to use the microphone.
    Microphone,
    Other,
}
fn trouble(code: i32) -> Trouble {
    match code as u32 {
        0x80045509 => Trouble::Speech,
        0x80070005 => Trouble::Microphone,
        _ => Trouble::Other,
    }
}

/// Hears until it is told to stop, or dropped. After a stop the last words still come.
pub struct Ear(Sender<()>);
impl Ear {
    pub fn stop(&self) {
        let _ = self.0.send(());
    }
}

/// `tag`: the language of the interface. It is not always one that Windows understands.
pub fn listen(tag: &'static str, tell: impl Fn(Heard) + Send + Sync + Clone + 'static) -> Ear {
    let (tx, rx) = channel();
    crate::util::thread("speech", move || {
        let run = || -> Result<()> {
            let r = recogniser(tag)?;
            let session = r.ContinuousRecognitionSession()?;
            // A longer silence than this means that it was forgotten.
            session.SetAutoStopSilenceTimeout(TimeSpan { Duration: 15 * 10_000_000 })?;
            let t = tell.clone();
            r.HypothesisGenerated(&TypedEventHandler::new(move |_, a: windows::core::Ref<SpeechRecognitionHypothesisGeneratedEventArgs>| {
                t(Heard::Maybe(a.ok()?.Hypothesis()?.Text()?.to_string()));
                Ok(())
            }))?;
            let t = tell.clone();
            session.ResultGenerated(&TypedEventHandler::new(move |_, a: windows::core::Ref<SpeechContinuousRecognitionResultGeneratedEventArgs>| {
                t(Heard::Surely(a.ok()?.Result()?.Text()?.to_string()));
                Ok(())
            }))?;
            let (over, ended) = channel();
            session.Completed(&TypedEventHandler::new(move |_, _| {
                let _ = over.send(());
                Ok(())
            }))?;
            session.StartAsync()?.join()?;
            loop {
                if ended.try_recv().is_ok() {
                    return Ok(());
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Err(RecvTimeoutError::Timeout) => {}
                    // Fails if it has just ended by itself.
                    _ => {
                        let _ = session.StopAsync().and_then(|a| a.join());
                        return Ok(());
                    }
                }
            }
        };
        let end = run();
        tell(Heard::Over(end.err().map(|e| trouble(e.code().0))));
    });
    Ear(tx)
}
fn recogniser(tag: &str) -> Result<SpeechRecognizer> {
    let all: Vec<String> = SpeechRecognizer::SupportedTopicLanguages()?.into_iter().filter_map(|l| Some(l.LanguageTag().ok()?.to_string())).collect();
    let own = SpeechRecognizer::SystemSpeechLanguage().and_then(|l| l.LanguageTag()).map(|t| t.to_string()).unwrap_or_default();
    let r = match pick(&all, tag, &own) {
        Some(t) => SpeechRecognizer::Create(&Language::CreateLanguage(&HSTRING::from(t))?)?,
        None => SpeechRecognizer::new()?,
    };
    r.Constraints()?.Append(&SpeechRecognitionTopicConstraint::Create(SpeechRecognitionScenario::Dictation, &HSTRING::new())?)?;
    r.CompileConstraintsAsync()?.join()?;
    Ok(r)
}
/// The one for the language `tag`: of several that one Windows itself listens in (`own`).
fn pick<'a>(all: &'a [String], tag: &str, own: &str) -> Option<&'a str> {
    let main = |t: &str| t.split('-').next().unwrap_or_default().to_lowercase();
    let fits = |t: &&String| main(t) == main(tag);
    all.iter().filter(fits).find(|t| t.eq_ignore_ascii_case(own) || t.eq_ignore_ascii_case(tag)).or_else(|| all.iter().find(fits)).map(|t| t.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_listens_in_the_language_of_the_bar() {
        let all: Vec<String> = ["en-GB", "en-US", "fr-CA", "fr-FR"].map(String::from).into();
        assert_eq!([pick(&all, "fr", "fr-FR"), pick(&all, "fr", "en-US"), pick(&all, "en-US", "fr-FR"), pick(&all, "pl", "fr-FR")], [Some("fr-FR"), Some("fr-CA"), Some("en-US"), None]);
    }
    #[test]
    fn what_windows_does_not_allow_is_told_apart() {
        assert_eq!([0x80045509u32, 0x80070005, 1].map(|c| trouble(c as i32)), [Trouble::Speech, Trouble::Microphone, Trouble::Other]);
    }
    /// Gets everything ready on this computer, without turning the microphone on.
    #[test]
    #[ignore]
    fn windows_gets_ready_to_listen() {
        let all: Vec<_> = SpeechRecognizer::SupportedTopicLanguages().unwrap().into_iter().map(|l| l.LanguageTag().unwrap().to_string()).collect();
        println!("{all:?}");
        let r = recogniser("fr").map(|r| r.State());
        println!("{r:?}");
        r.unwrap().unwrap();
    }
}
