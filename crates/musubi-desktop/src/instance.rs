//! One Musubi per person on Windows and Linux, where a second launch is a second process (macOS
//! hands it to the running app as a reopen): the first listens, and a later one asks it to open
//! its window, then exits.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, BufRead as _, BufReader},
    path::{Path, PathBuf},
    time::Duration,
};

/// How long a launch waits on the other end before deciding nobody is there.
const WAIT: Duration = Duration::from_millis(500);
/// A Musubi that took the lock a moment ago may not listen yet, so a later launch asks this
/// many times within `WAIT`.
const ASK_TRIES: u32 = 10;
/// A Musubi that quits hands the mice back first; past this it is taken to be staying.
#[cfg(any(windows, test))]
const QUITTING: Duration = Duration::from_secs(10);
/// In bytes: longer lines are no request of ours.
const LONGEST: u64 = 128;
/// After a failed accept, as when the process is out of file handles: a pause, not a spin.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

/// What a later launch asks of the running Musubi, as one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Bring the window forward, opening it again if it was closed.
    Open,
}

impl Request {
    const ALL: [Request; 1] = [Request::Open];

    fn line(self) -> &'static str {
        match self {
            Request::Open => "open\n",
        }
    }

    fn parse(line: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|request| request.line().trim_end() == line.trim_end())
    }
}

#[must_use = "dropping the listener stops listening"]
pub enum Claim {
    /// No other Musubi runs: this one does, listening for later launches when it could.
    Alone(Option<Listener>),
    /// Another Musubi runs, and was asked.
    Running,
}

/// Becomes the running Musubi, or asks the one already running for `request`; a start at
/// login asks for nothing and only steps aside.
pub fn claim(place: &Path, request: Option<Request>) -> Claim {
    match take(place, request, transport::ask, transport::listen) {
        Ok(Some(listener)) => Claim::Alone(Some(listener)),
        Ok(None) => Claim::Running,
        Err(error) => {
            tracing::warn!(%error, place = %place.display(), "could not listen for later launches");
            Claim::Alone(None)
        }
    }
}

/// Waits for the Musubi running to let go of `place`, as it does on quitting, for a while.
#[cfg(any(windows, test))]
pub fn wait_for_the_last(place: &Path) {
    let free = || File::open(lock_path(place)).is_ok_and(|lock| lock.try_lock().is_ok());
    let started = std::time::Instant::now();
    while !free() && started.elapsed() < QUITTING {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Where to listen: the runtime folder Linux keeps per person, which only they can reach, else
/// beside the settings.
#[cfg(target_os = "linux")]
pub fn place(settings: &Path) -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| settings.to_path_buf())
        .join("musubi.sock")
}

/// Where the port is written: beside the settings.
#[cfg(windows)]
pub fn place(settings: &Path) -> PathBuf {
    settings.join("instance")
}

/// Beside `place`. The system lets go of a lock when its process ends, crashed or not, so
/// whoever holds it is the Musubi running.
fn lock_path(place: &Path) -> PathBuf {
    let mut path = place.as_os_str().to_owned();
    path.push(".lock");
    PathBuf::from(path)
}

type Ask = fn(&Path, Option<Request>) -> bool;
type Listen = fn(&Path) -> io::Result<Transport>;

/// `Ok(None)` when another Musubi holds the lock.
fn take(
    place: &Path,
    request: Option<Request>,
    ask: Ask,
    listen: Listen,
) -> io::Result<Option<Listener>> {
    if let Some(dir) = place.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(lock_path(place))?;
    match lock.try_lock() {
        Ok(()) => match listen(place) {
            Ok(transport) => Ok(Some(Listener { transport, lock })),
            Err(error) => {
                // Still the one running, deaf or not: held until it exits, the lock keeps a
                // later launch from starting a second Musubi.
                std::mem::forget(lock);
                Err(error)
            }
        },
        Err(TryLockError::WouldBlock) => {
            if !ask_holder(place, request, ask) {
                tracing::warn!("another Musubi holds the lock but did not answer");
            }
            Ok(None)
        }
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn ask_holder(place: &Path, request: Option<Request>, ask: Ask) -> bool {
    // Windows keeps a process in the background from bringing a window forward unless the
    // one in front allows it; this launch is the one in front. SAFETY: takes no pointers.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
            windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
        );
    }
    (0..ASK_TRIES).any(|attempt| {
        if attempt > 0 {
            std::thread::sleep(WAIT / ASK_TRIES);
        }
        ask(place, request)
    })
}

enum Transport {
    #[cfg(any(target_os = "linux", all(unix, test)))]
    Unix(std::os::unix::net::UnixListener),
    #[cfg(any(windows, test))]
    Loopback(loopback::Listener),
}

/// The running Musubi's ear for later launches, and its hold on the lock.
pub struct Listener {
    transport: Transport,
    lock: File,
}

impl Listener {
    /// Hands each request a later launch makes to `on_request`, on a thread of its own.
    pub fn serve(self, on_request: impl Fn(Request) + Send + 'static) {
        let Listener { transport, lock } = self;
        let spawned = std::thread::Builder::new()
            .name("musubi-instance".into())
            .spawn(move || {
                match transport {
                    #[cfg(any(target_os = "linux", all(unix, test)))]
                    Transport::Unix(listener) => unix::serve(&listener, &on_request),
                    #[cfg(any(windows, test))]
                    Transport::Loopback(listener) => listener.serve(&on_request),
                }
                drop(lock);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not listen for later launches");
        }
    }
}

/// The one line a later launch sends, if it sends one in time.
fn read_request(stream: impl std::io::Read) -> Option<Request> {
    let mut line = String::new();
    BufReader::new(stream.take(LONGEST))
        .read_line(&mut line)
        .ok()?;
    Request::parse(&line)
}

/// Waits out a failed accept, which would otherwise end listening for good.
fn accept_failed(error: &io::Error) {
    tracing::debug!(%error, "could not take in a later launch");
    std::thread::sleep(ACCEPT_AGAIN);
}

#[cfg(any(target_os = "linux", all(unix, test)))]
mod unix {
    use std::{
        io::{self, Write as _},
        os::unix::net::{UnixListener, UnixStream},
        path::Path,
    };

    use super::{Request, Transport, WAIT};

    pub fn listen(path: &Path) -> io::Result<Transport> {
        // Left by a Musubi that did not quit cleanly: the lock says none runs now.
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Ok(Transport::Unix(UnixListener::bind(path)?))
    }

    /// Whether a Musubi answered on `path`, and was asked for `request`.
    pub fn ask(path: &Path, request: Option<Request>) -> bool {
        let Ok(mut stream) = UnixStream::connect(path) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(WAIT));
        if let Some(request) = request {
            let _ = stream.write_all(request.line().as_bytes());
        }
        true
    }

    pub fn serve(listener: &UnixListener, on_request: &dyn Fn(Request)) {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(WAIT));
                    if let Some(request) = super::read_request(&stream) {
                        on_request(request);
                    }
                }
                Err(error) => super::accept_failed(&error),
            }
        }
    }
}

#[cfg(any(windows, test))]
mod loopback {
    use std::{
        hash::{BuildHasher as _, Hasher as _},
        io::{self, BufRead as _, BufReader, Read as _, Write as _},
        net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
        path::Path,
    };

    use super::{LONGEST, Request, Transport, WAIT};

    pub struct Listener {
        listener: TcpListener,
        token: String,
    }

    pub fn listen(file: &Path) -> io::Result<Transport> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let token = new_token();
        let port = listener.local_addr()?.port();
        std::fs::write(file, format!("{port} {token}\n"))?;
        Ok(Transport::Loopback(Listener { listener, token }))
    }

    /// Whether the Musubi `file` names answered, and was asked for `request`.
    pub fn ask(file: &Path, request: Option<Request>) -> bool {
        let written = std::fs::read_to_string(file).unwrap_or_default();
        let Some((port, token)) = parse_place(&written) else {
            return false;
        };
        let Some(mut stream) = reach(port, token) else {
            return false;
        };
        if let Some(request) = request {
            let _ = stream.write_all(request.line().as_bytes());
        }
        true
    }

    /// The port and token a file holds.
    fn parse_place(text: &str) -> Option<(u16, &str)> {
        let (port, token) = text.trim().split_once(' ')?;
        Some((port.parse().ok()?, token))
    }

    /// Connects to `port` if what answers greets with `token`: after a crash another program
    /// may hold the port the file names.
    fn reach(port: u16, token: &str) -> Option<TcpStream> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&address, WAIT).ok()?;
        stream.set_read_timeout(Some(WAIT)).ok()?;
        stream.set_write_timeout(Some(WAIT)).ok()?;
        let mut greeting = String::new();
        BufReader::new((&stream).take(LONGEST))
            .read_line(&mut greeting)
            .ok()?;
        (greeting == greeting_for(token)).then_some(stream)
    }

    fn greeting_for(token: &str) -> String {
        format!("musubi {token}\n")
    }

    /// Different for every start: the standard library seeds each hasher from the system's
    /// randomness.
    fn new_token() -> String {
        let mut hasher = std::hash::RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        format!("{:016x}", hasher.finish())
    }

    impl Listener {
        pub fn serve(self, on_request: &dyn Fn(Request)) {
            let greeting = greeting_for(&self.token);
            for stream in self.listener.incoming() {
                let mut stream = match stream {
                    Ok(stream) => stream,
                    Err(error) => {
                        super::accept_failed(&error);
                        continue;
                    }
                };
                let _ = stream.set_read_timeout(Some(WAIT));
                let _ = stream.set_write_timeout(Some(WAIT));
                if stream.write_all(greeting.as_bytes()).is_err() {
                    continue;
                }
                if let Some(request) = super::read_request(&stream) {
                    on_request(request);
                }
            }
        }
    }
}

#[cfg(windows)]
use loopback as transport;
#[cfg(target_os = "linux")]
use unix as transport;
/// On macOS only the tests claim, through a socket as on Linux.
#[cfg(all(target_os = "macos", test))]
use unix as transport;

#[cfg(test)]
mod tests {
    use std::{
        io::Write as _,
        sync::{Arc, Barrier, mpsc},
    };

    use super::*;

    type Claimer = fn(&Path, Option<Request>) -> io::Result<Option<Listener>>;

    fn scratch(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "musubi-instance-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn listen(listener: Listener) -> mpsc::Receiver<Request> {
        let (sender, requests) = mpsc::channel();
        listener.serve(move |request| {
            let _ = sender.send(request);
        });
        requests
    }

    #[test]
    fn a_request_reads_back_as_itself_and_anything_else_is_ignored() {
        assert_eq!(Request::parse(Request::Open.line()), Some(Request::Open));
        assert_eq!(
            read_request(Request::Open.line().as_bytes()),
            Some(Request::Open)
        );
        assert_eq!(Request::parse("close\n"), None);
        assert_eq!(read_request(&b""[..]), None, "a launch that only looked");
        assert_eq!(read_request("o".repeat(1000).as_bytes()), None);
    }

    /// Every way of listening this system can test.
    fn transports() -> Vec<(&'static str, Claimer)> {
        vec![
            ("loopback", |place, request| {
                take(place, request, loopback::ask, loopback::listen)
            }),
            #[cfg(unix)]
            ("unix", |place, request| {
                take(place, request, unix::ask, unix::listen)
            }),
        ]
    }

    #[test]
    fn the_first_launch_runs_alone_and_the_next_finds_it() {
        let place = scratch("first");
        let Claim::Alone(Some(listener)) = claim(&place, None) else {
            panic!("the first launch is alone and listens");
        };
        let requests = listen(listener);
        assert!(matches!(claim(&place, Some(Request::Open)), Claim::Running));
        assert_eq!(requests.recv_timeout(WAIT * 4), Ok(Request::Open));
    }

    #[test]
    fn after_an_update_the_new_one_waits_for_the_old_to_let_go() {
        let place = scratch("after-update");
        let lock = File::create(lock_path(&place)).unwrap();
        lock.lock().unwrap();
        let quitting = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(lock);
        });
        let started = std::time::Instant::now();
        wait_for_the_last(&place);
        let waited = started.elapsed();
        assert!(
            waited >= Duration::from_millis(150) && waited < QUITTING,
            "{waited:?}"
        );
        quitting.join().unwrap();
        assert!(matches!(claim(&place, None), Claim::Alone(Some(_))));
    }

    #[test]
    fn a_later_launch_reaches_the_first_and_asks_it_to_open() {
        for (name, claim) in transports() {
            let place = scratch(name);
            let first = claim(&place, Some(Request::Open)).unwrap().expect(name);
            let requests = listen(first);
            assert!(
                claim(&place, Some(Request::Open)).unwrap().is_none(),
                "{name}"
            );
            assert_eq!(requests.recv_timeout(WAIT * 4), Ok(Request::Open), "{name}");
        }
    }

    #[test]
    fn a_start_at_login_steps_aside_without_asking() {
        for (name, claim) in transports() {
            let place = scratch(name);
            let requests = listen(claim(&place, None).unwrap().expect(name));
            assert!(claim(&place, None).unwrap().is_none(), "{name}");
            assert!(
                requests.recv_timeout(WAIT * 2).is_err(),
                "{name}: nothing asked"
            );
        }
    }

    #[test]
    fn two_launches_at_once_make_one_musubi() {
        for (name, claim) in transports() {
            for _ in 0..20 {
                let place = Arc::new(scratch(name));
                let start = Arc::new(Barrier::new(2));
                let launches: Vec<_> = (0..2)
                    .map(|_| {
                        let (place, start) = (place.clone(), start.clone());
                        std::thread::spawn(move || {
                            start.wait();
                            let claimed = claim(&place, Some(Request::Open)).unwrap();
                            // Listening at once, as Musubi does, so the other is answered.
                            claimed.map(listen)
                        })
                    })
                    .collect();
                let running: Vec<_> = launches
                    .into_iter()
                    .filter_map(|launch| launch.join().unwrap())
                    .collect();
                assert_eq!(running.len(), 1, "{name}");
                assert_eq!(
                    running[0].recv_timeout(WAIT * 4),
                    Ok(Request::Open),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn a_musubi_that_holds_the_lock_but_does_not_listen_yet_is_given_way() {
        for (name, claim) in transports() {
            let place = scratch(name);
            let held = File::create(lock_path(&place)).unwrap();
            held.try_lock().unwrap();
            assert!(
                claim(&place, Some(Request::Open)).unwrap().is_none(),
                "{name}"
            );
            drop(held);
            assert!(
                claim(&place, Some(Request::Open)).unwrap().is_some(),
                "{name}: let go, it is taken"
            );
        }
    }

    #[test]
    fn what_a_musubi_that_crashed_left_behind_is_taken_over() {
        for (name, claim) in transports() {
            let place = scratch(name);
            drop(claim(&place, None).unwrap().expect(name));
            assert!(place.exists(), "{name}: left behind");
            assert!(
                claim(&place, Some(Request::Open)).unwrap().is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn a_port_another_program_answers_on_is_not_taken_for_musubi() {
        let stranger = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = stranger.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in stranger.incoming().map_while(Result::ok) {
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n");
            }
        });
        let place = scratch("loopback");
        std::fs::write(&place, format!("{port} 0123456789abcdef\n")).unwrap();
        assert!(!loopback::ask(&place, Some(Request::Open)));
    }
}
