//! Notes the mouse buttons the system reports, known to Musubi or not, for a person's report
//! of one it misses (`record`).

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

type Sink = Box<dyn Fn(String) + Send>;

/// Read on every mouse event, so it costs no lock while nobody records.
static ON: AtomicBool = AtomicBool::new(false);
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

pub(crate) fn set(sink: Option<Sink>) {
    ON.store(sink.is_some(), Ordering::Relaxed);
    *SINK.lock().unwrap_or_else(PoisonError::into_inner) = sink;
}

pub(crate) fn note(line: impl FnOnce() -> String) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if let Some(sink) = SINK.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        sink(line());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn lines_reach_the_sink_only_while_one_is_set() {
        let (sender, lines) = mpsc::channel();
        note(|| panic!("nobody records"));
        set(Some(Box::new(move |line| {
            let _ = sender.send(line);
        })));
        note(|| "button 9".to_owned());
        set(None);
        note(|| panic!("no longer"));
        assert_eq!(lines.iter().collect::<Vec<_>>(), ["button 9"]);
    }
}
