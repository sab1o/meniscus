//! One lasting thread for small work that comes again and again, as the photos of what is behind the glass.
//! The driver of an NVIDIA card keeps about 200 bytes for each thread that ever ended in a process that
//! draws, for good: a thread for each photo came to 45 MB in two hours (`--shots .../wear`, "threads").

use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

type Work = Box<dyn FnOnce() + Send>;

fn begin() -> Sender<Work> {
    let (to, from) = channel::<Work>();
    let _ = std::thread::Builder::new().name("helper".into()).spawn(move || {
        // What goes wrong in one is not to take those that wait along.
        from.into_iter().for_each(|w| _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(w)));
    });
    to
}

/// Does `work` soon, after what was asked for before. False where that cannot be: then it is never done.
pub fn soon(work: impl FnOnce() + Send + 'static) -> bool {
    static TO: Mutex<Option<Sender<Work>>> = Mutex::new(None);
    let mut to = TO.lock().unwrap_or_else(|e| e.into_inner());
    match to.get_or_insert_with(begin).send(Box::new(work)) {
        Ok(()) => true,
        // The thread could not begin.
        Err(back) => to.insert(begin()).send(back.0).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_fault_costs_nothing_else() {
        super::soon(|| panic!("on purpose"));
        let (to, from) = std::sync::mpsc::channel();
        assert!(super::soon(move || _ = to.send(7)));
        assert_eq!(from.recv_timeout(std::time::Duration::from_secs(5)), Ok(7));
    }

    #[test]
    fn it_is_one_thread_and_keeps_the_order() {
        let (to, from) = std::sync::mpsc::channel();
        for i in 0..5 {
            let to = to.clone();
            super::soon(move || _ = to.send((i, std::thread::current().id())));
        }
        let all: Vec<_> = (0..5).map(|_| from.recv().unwrap()).collect();
        assert!(all.iter().enumerate().all(|(i, a)| a.0 == i && a.1 == all[0].1));
    }
}
