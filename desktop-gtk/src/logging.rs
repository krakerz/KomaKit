//! Log to stderr and to a file per launch in `<home>/logs`, for problems on PCs we can't see.
//!
//! Every event goes to the file in one unbuffered write without a lock, so the file is complete up
//! to a crash and a crash can't wait for a half-written event. Panics and, on Windows, native
//! crashes (say in a graphics driver) add a record of their own. A normal end writes
//! `KomaKit closed`: a log without that line means the run ended badly, unless `RUST_LOG` hides
//! info messages.
//!
//! Users send these files to us, so [`scrub`] removes their home folder and what URLs may hide.

use gtk4::glib;
use std::borrow::Cow;
use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::layer::{Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

/// Log files kept, this launch's included.
const KEEP_LOGS: usize = 10;
const PREFIX: &str = "komakit-";
const SUFFIX: &str = ".log";
/// Up to this size events go into the file, so a message in a loop can't fill the disk.
const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;
const FULL_NOTICE: &str = "The log is full, only crashes are added from here on.\n";

/// This launch's file. Static, so the crash handlers can reach it from anywhere.
static LOG: OnceLock<LogFile> = OnceLock::new();
/// The user's home folders, for [`scrub`].
static HOMES: OnceLock<Vec<HomeDir>> = OnceLock::new();

/// Where the log files go.
pub fn log_dir(home: &Path) -> PathBuf {
    home.join("logs")
}

/// Sets up logging. Call it once, before anything uses GTK. Without a log file it still logs to
/// stderr.
pub fn init(home: &Path) {
    HOMES.get_or_init(home_dirs);
    let dir = log_dir(home);
    let opened = LogFile::create_in(&dir).map(|log| LOG.get_or_init(|| log));

    let filter = std::env::var("RUST_LOG")
        .ok()
        .filter(|rules| !rules.trim().is_empty())
        .and_then(|rules| EnvFilter::try_new(rules).ok())
        .unwrap_or_else(|| EnvFilter::new("info"));
    let stderr_layer = tracing_subscriber::fmt::layer()
        .with_timer(LocalTime)
        .with_ansi(io::stderr().is_terminal())
        .log_internal_errors(false)
        .with_writer(|| ScrubbedStderr);
    // The file comes first: stderr can block, for example on a full pipe.
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(opened.as_ref().ok().map(|log| file_layer(log)))
        .with(stderr_layer)
        .try_init();

    panic::set_hook(Box::new(log_panic));
    #[cfg(windows)]
    if opened.is_ok() {
        native_crash::install();
    }
    glib::log_set_writer_func(|level, fields| {
        log_glib_message(level, fields);
        glib::LogWriterOutput::Handled
    });

    if let Err(err) = opened {
        tracing::warn!("no log file in {}: {err}", dir.display());
    }
    log_environment();
}

/// Crashes on purpose if `KOMAKIT_TEST_CRASH` is `panic` or, on Windows, `native` (needs a release
/// build), to check that the log shows it.
pub fn crash_if_asked() {
    let kind = std::env::var_os("KOMAKIT_TEST_CRASH").unwrap_or_default();
    if kind == "panic" {
        panic!("KOMAKIT_TEST_CRASH=panic");
    }
    #[cfg(windows)]
    if kind == "native" {
        let null = std::hint::black_box(std::ptr::null_mut::<u8>());
        // SAFETY: invalid on purpose. The volatile write faults, which ends the process.
        unsafe { null.write_volatile(1) };
    }
}

fn log_environment() {
    tracing::info!("KomaKit Desktop {}", env!("CARGO_PKG_VERSION"));
    let os = glib::os_info("PRETTY_NAME");
    tracing::info!(
        "OS: {} ({})",
        os.as_deref().unwrap_or(std::env::consts::OS),
        std::env::consts::ARCH
    );
    tracing::info!(
        "GTK {}.{}.{}",
        gtk4::major_version(),
        gtk4::minor_version(),
        gtk4::micro_version()
    );
    let vars = ["GSK_RENDERER", "GDK_DISABLE", "GDK_BACKEND", "GDK_DEBUG"].map(|name| {
        let value = std::env::var_os(name);
        let value = value.as_ref().map_or("-".into(), |v| v.to_string_lossy());
        format!("{name}={value}")
    });
    tracing::info!("{}", vars.join(" "));
}

fn file_layer<S>(log: &'static LogFile) -> impl Layer<S>
where
    S: tracing::Subscriber + for<'span> LookupSpan<'span>,
{
    tracing_subscriber::fmt::layer()
        .with_timer(LocalTime)
        .with_ansi(false)
        // It would report a failed write with `eprintln!`, which can panic.
        .log_internal_errors(false)
        .with_writer(move || log)
}

struct LogFile {
    file: File,
    /// Bytes of events so far, including dropped ones.
    written: AtomicU64,
}

impl LogFile {
    fn create_in(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Some file systems have no modes; the log is still worth having there.
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        // Before the new file exists: after a clock change its name may not sort last.
        prune(dir, KEEP_LOGS - 1);
        let name = format!(
            "{PREFIX}{}-{}{SUFFIX}",
            local_time("%Y%m%d-%H%M%S"),
            std::process::id()
        );
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        Ok(Self {
            file: options.open(dir.join(name))?,
            written: AtomicU64::new(0),
        })
    }

    /// Writes a crash record, also when the log is full.
    fn write_crash(&self, text: &str) {
        let _ = (&self.file).write_all(scrub(text).as_bytes());
    }
}

/// Takes one whole event per call, which is how `tracing_subscriber` writes them.
impl Write for &LogFile {
    fn write(&mut self, event: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(event);
        let text = scrub(&text);
        let size = text.len() as u64;
        let before = self.written.fetch_add(size, Ordering::Relaxed);
        if before + size <= MAX_LOG_BYTES {
            (&self.file).write_all(text.as_bytes())?;
        } else if before <= MAX_LOG_BYTES {
            // Only the event that crosses the limit gets here.
            (&self.file).write_all(FULL_NOTICE.as_bytes())?;
        }
        Ok(event.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Stderr with [`scrub`], since users also copy from a terminal.
struct ScrubbedStderr;

impl Write for ScrubbedStderr {
    fn write(&mut self, event: &[u8]) -> io::Result<usize> {
        io::stderr().write_all(scrub(&String::from_utf8_lossy(event)).as_bytes())?;
        Ok(event.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}

/// Deletes all but the newest `keep` log files. Their names sort by time.
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(PREFIX) && name.ends_with(SUFFIX)
        })
        .map(|entry| entry.path())
        .collect();
    logs.sort();
    let excess = logs.len().saturating_sub(keep);
    for old in &logs[..excess] {
        let _ = fs::remove_file(old);
    }
}

/// Local time with its UTC offset, to match what the user tells us.
struct LocalTime;

impl FormatTime for LocalTime {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        w.write_str(&local_time("%Y-%m-%dT%H:%M:%S.%f%:z"))
    }
}

/// The current time in a `g_date_time_format` format.
fn local_time(format: &str) -> String {
    glib::DateTime::now_local()
        .and_then(|now| now.format(format))
        .map_or_else(|_| "unknown-time".to_owned(), Into::into)
}

/// Bypasses tracing, which may be what panicked.
fn log_panic(info: &panic::PanicHookInfo<'_>) {
    let write = |text: &str| {
        if let Some(log) = LOG.get() {
            log.write_crash(text);
        }
        let _ = ScrubbedStderr.write_all(text.as_bytes());
    };
    let thread = std::thread::current();
    write(&format!(
        "{} PANIC in thread '{}': {info}\n",
        local_time("%Y-%m-%dT%H:%M:%S.%f%:z"),
        thread.name().unwrap_or("unnamed")
    ));
    // A write of its own: collecting it takes a while and can fail.
    write(&format!("{}\n", std::backtrace::Backtrace::force_capture()));
}

/// Passes a GLib or GTK message on to tracing. GLib calls this from any thread.
fn log_glib_message(level: glib::LogLevel, fields: &[glib::LogField<'_>]) {
    thread_local! {
        static BUSY: Cell<bool> = const { Cell::new(false) };
    }
    // The event's time comes from GLib too, so a message about that would never end.
    if BUSY.replace(true) {
        return;
    }
    // The caller is C code, which a panic must not reach. The panic hook has logged it by then.
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        let field = |key: &str| {
            fields
                .iter()
                .find(|field| field.key() == key)
                .and_then(glib::LogField::value_bytes)
                .map(String::from_utf8_lossy)
        };
        let domain = field("GLIB_DOMAIN").unwrap_or("-".into());
        let message = field("MESSAGE").unwrap_or_default();
        match level {
            glib::LogLevel::Error | glib::LogLevel::Critical => {
                tracing::error!(target: "gtk", "{domain}: {message}");
            }
            glib::LogLevel::Warning => tracing::warn!(target: "gtk", "{domain}: {message}"),
            glib::LogLevel::Message => tracing::info!(target: "gtk", "{domain}: {message}"),
            glib::LogLevel::Info | glib::LogLevel::Debug => {
                tracing::debug!(target: "gtk", "{domain}: {message}");
            }
        }
    }));
    BUSY.set(false);
}

/// Replaces the user's home folder with `~`, and removes logins, queries and fragments from
/// `http(s)` URLs, which can hold tokens.
fn scrub(text: &str) -> Cow<'_, str> {
    scrub_with(text, HOMES.get().map_or(&[], Vec::as_slice))
}

fn scrub_with<'a>(text: &'a str, homes: &[HomeDir]) -> Cow<'a, str> {
    match scrub_homes(text, homes) {
        Cow::Borrowed(text) => scrub_urls(text),
        Cow::Owned(text) => Cow::Owned(scrub_urls(&text).into_owned()),
    }
}

/// A home folder, split at its separators so that it's found however they are written.
#[derive(Debug, PartialEq, Eq)]
struct HomeDir(Vec<String>);

const SEPARATORS: [char; 2] = ['/', '\\'];

impl HomeDir {
    /// `None` for an empty path or a root, which would match everywhere.
    fn new(path: &str) -> Option<Self> {
        let path = path.trim_end_matches(SEPARATORS);
        path.contains(SEPARATORS).then(|| {
            let mut parts: Vec<String> = path
                .split(SEPARATORS)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            if path.starts_with(SEPARATORS) {
                parts.insert(0, String::new());
            }
            Self(parts)
        })
    }

    /// The length of this folder's path at the start of `text`, if it's there.
    fn match_len(&self, text: &str) -> Option<usize> {
        let mut rest = text;
        for (i, part) in self.0.iter().enumerate() {
            if i > 0 {
                // One or more: JSON and `{:?}` double a backslash.
                let next = rest.trim_start_matches(SEPARATORS);
                if next.len() == rest.len() {
                    return None;
                }
                rest = next;
            }
            let found = rest.get(..part.len())?;
            let same = if cfg!(windows) {
                found.eq_ignore_ascii_case(part)
            } else {
                found == part
            };
            if !same {
                return None;
            }
            rest = &rest[part.len()..];
        }
        // `/home/al` isn't the start of `/home/alex`.
        let ends = !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
        ends.then_some(text.len() - rest.len())
    }
}

fn home_dirs() -> Vec<HomeDir> {
    let mut homes: Vec<HomeDir> = ["HOME", "USERPROFILE"]
        .iter()
        .filter_map(std::env::var_os)
        .filter_map(|path| HomeDir::new(&path.to_string_lossy()))
        .collect();
    // The deepest first, in case one is inside the other.
    homes.sort_by_key(|home| std::cmp::Reverse(home.0.len()));
    homes
}

fn scrub_homes<'a>(text: &'a str, homes: &[HomeDir]) -> Cow<'a, str> {
    let mut out = String::new();
    let mut done = 0;
    for (at, _) in text.char_indices() {
        if at < done {
            continue;
        }
        if let Some(len) = homes.iter().find_map(|home| home.match_len(&text[at..])) {
            out.push_str(&text[done..at]);
            out.push('~');
            done = at + len;
        }
    }
    if done == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[done..]);
    Cow::Owned(out)
}

fn scrub_urls(text: &str) -> Cow<'_, str> {
    if !text.contains("://") {
        return Cow::Borrowed(text);
    }
    // ASCII lowercasing keeps byte offsets, so positions are valid in `text` too.
    let lower = text.to_ascii_lowercase();
    // Where the next URL starts, and where its part after `://` does.
    let next_url = |from: usize| {
        ["http://", "https://"]
            .iter()
            .filter_map(|scheme| {
                let start = from + lower[from..].find(scheme)?;
                Some((start, start + scheme.len()))
            })
            .min()
    };
    // Quotes like `'` may be part of a URL. Losing one is better than showing half a token.
    let ends_url = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>');

    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    while let Some((_, host)) = next_url(done) {
        out.push_str(&text[done..host]);
        let limit = next_url(host).map_or(text.len(), |(start, _)| start);
        let url = &text[host..limit];
        let url = &url[..url.find(ends_url).unwrap_or(url.len())];
        let address = &url[..url.find(['?', '#']).unwrap_or(url.len())];
        let authority = &address[..address.find(SEPARATORS).unwrap_or(address.len())];
        let login = authority.rfind('@').map_or(0, |at| at + 1);
        out.push_str(&address[login..]);
        done = host + address.len();
        if address.len() < url.len() {
            out.push_str("?…");
            // Not up to `limit`: a query can hold another URL.
            done += text[done..].find(ends_url).unwrap_or(text.len() - done);
        }
    }
    out.push_str(&text[done..]);
    Cow::Owned(out)
}

/// Records native crashes, which end the process without a panic.
#[cfg(windows)]
mod native_crash {
    use super::LOG;
    use std::ffi::c_void;
    use std::fmt::{self, Write as _};
    use std::io::Write as _;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, EXCEPTION_RECORD, RtlCaptureStackBackTrace,
        SetUnhandledExceptionFilter,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;

    const MAX_FRAMES: usize = 32;

    pub fn install() {
        // SAFETY: `on_crash` has the required signature and lives as long as the process.
        unsafe { SetUnhandledExceptionFilter(Some(on_crash)) };
    }

    /// Runs on the crashed thread, in a process that may be damaged: it must not allocate, lock or
    /// use tracing. Each line is written on its own, the most important first, because looking up
    /// a module can block.
    unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
        static BUSY: AtomicBool = AtomicBool::new(false);
        // A crash in here must not start over.
        if BUSY.swap(true, Ordering::AcqRel) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: Windows passes pointers that are valid during this call; null is checked anyway.
        let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
        if let Some(record) = record {
            write_line(|line| describe(line, record));
            write_line(|line| {
                line.write_str("  in ")?;
                write_location(line, record.ExceptionAddress)
            });
        }
        // SAFETY: has no preconditions.
        let thread = unsafe { GetCurrentThreadId() };
        write_line(|line| write!(line, "  thread {thread}, stack:"));

        let mut frames = [ptr::null_mut::<c_void>(); MAX_FRAMES];
        // SAFETY: `frames` has room for `MAX_FRAMES` addresses, and the hash is optional.
        let count = unsafe {
            RtlCaptureStackBackTrace(0, MAX_FRAMES as u32, frames.as_mut_ptr(), ptr::null_mut())
        };
        for &frame in frames.iter().take(usize::from(count)) {
            write_line(|line| {
                line.write_str("    ")?;
                write_location(line, frame)
            });
        }
        // Windows then handles and records the crash as usual.
        EXCEPTION_CONTINUE_SEARCH
    }

    fn describe(line: &mut Line, record: &EXCEPTION_RECORD) -> fmt::Result {
        write!(
            line,
            "NATIVE CRASH: exception {:#X} at {:#x}",
            record.ExceptionCode as u32, record.ExceptionAddress as usize
        )?;
        if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && record.NumberParameters >= 2 {
            let access = match record.ExceptionInformation[0] {
                0 => "reading",
                1 => "writing",
                8 => "executing",
                _ => "accessing",
            };
            write!(line, ", {access} {:#x}", record.ExceptionInformation[1])?;
        }
        Ok(())
    }

    /// Writes `address` as `module+0xoffset`, or as it is when it's in no module.
    fn write_location(line: &mut Line, address: *mut c_void) -> fmt::Result {
        let mut module = ptr::null_mut();
        // SAFETY: with FROM_ADDRESS the "name" is only looked up as an address, never read, and
        // `module` is a valid place for the result.
        let found = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                address.cast_const().cast(),
                &mut module,
            )
        };
        if found == 0 || module.is_null() {
            return write!(line, "{:#x}", address as usize);
        }
        let mut path = [0_u16; 512];
        // SAFETY: `path` has room for the length passed.
        let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
        let path = path.get(..len as usize).unwrap_or_default();
        // The folder isn't needed, and could name the user.
        let name = path
            .rsplit(|&unit| unit == u16::from(b'\\'))
            .next()
            .unwrap_or_default();
        for c in char::decode_utf16(name.iter().copied()) {
            line.write_char(c.unwrap_or(char::REPLACEMENT_CHARACTER))?;
        }
        write!(line, "+{:#x}", address as usize - module as usize)
    }

    /// Formats a line on the stack and writes it straight to the file.
    fn write_line(format: impl FnOnce(&mut Line) -> fmt::Result) {
        let mut line = Line {
            bytes: [0; 384],
            len: 0,
        };
        // An error only means that the line was too long; its start is still useful.
        let _ = format(&mut line);
        // `write_str` keeps the last byte free.
        line.bytes[line.len] = b'\n';
        if let Some(log) = LOG.get() {
            let _ = (&log.file).write_all(&line.bytes[..=line.len]);
        }
    }

    struct Line {
        bytes: [u8; 384],
        len: usize,
    }

    impl fmt::Write for Line {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            let room = self.bytes.len() - 1 - self.len;
            let fits = text.floor_char_boundary(room);
            self.bytes[self.len..self.len + fits].copy_from_slice(&text.as_bytes()[..fits]);
            self.len += fits;
            if fits < text.len() {
                return Err(fmt::Error);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder in the temp directory that is removed again.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("komakit-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create test dir");
            Self(dir)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .expect("read test dir")
                .map(|entry| {
                    let name = entry.expect("entry").file_name();
                    name.into_string().expect("UTF-8 name")
                })
                .collect();
            names.sort();
            names
        }

        /// The text of the only file.
        fn log_text(&self) -> String {
            let names = self.names();
            assert_eq!(names.len(), 1, "{names:?}");
            fs::read_to_string(self.0.join(&names[0])).expect("read log")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn homes(paths: &[&str]) -> Vec<HomeDir> {
        paths.iter().filter_map(|path| HomeDir::new(path)).collect()
    }

    #[test]
    fn home_folder_becomes_a_tilde_with_any_separator() {
        let win = homes(&[r"C:\Users\Zoë K"]);
        for (text, want) in [
            (r"open C:\Users\Zoë K\a.txt", r"open ~\a.txt"),
            ("open C:/Users/Zoë K/a.txt", "open ~/a.txt"),
            (r#"{"p":"C:\\Users\\Zoë K\\a"}"#, r#"{"p":"~\\a"}"#),
            (r"C:\Users\Zoë K", "~"),
            (r"C:\Users\Zoë Kim\a", r"C:\Users\Zoë Kim\a"),
            (r"C:\Users\Zo", r"C:\Users\Zo"),
        ] {
            assert_eq!(scrub_with(text, &win), want, "{text}");
        }
        let unix = homes(&["/home/al/"]);
        for (text, want) in [
            ("'/home/al/x' and /home/al", "'~/x' and ~"),
            ("/home/alex/x /home/al_2", "/home/alex/x /home/al_2"),
            ("ünï…/home/al/ß", "ünï…~/ß"),
        ] {
            assert_eq!(scrub_with(text, &unix), want, "{text}");
        }
        assert!(matches!(scrub_with("nothing", &unix), Cow::Borrowed(_)));
    }

    #[cfg(windows)]
    #[test]
    fn home_folder_is_found_in_another_case() {
        let win = homes(&[r"C:\Users\Al"]);
        assert_eq!(scrub_with(r"c:\users\al\x", &win), r"~\x");
    }

    #[test]
    fn empty_and_root_homes_are_ignored() {
        assert_eq!(homes(&["", "/", "//", r"C:\", "C:", r"\"]), []);
    }

    #[test]
    fn urls_lose_logins_queries_and_fragments() {
        for (text, want) in [
            ("GET https://a.b/c?token=x&y=1 ok", "GET https://a.b/c?… ok"),
            ("https://a.b/c#token=x", "https://a.b/c?…"),
            ("https://a.b?x#y", "https://a.b?…"),
            ("HTTP://me:p@ss@a.b:80/c", "HTTP://a.b:80/c"),
            ("http://a.b/@me", "http://a.b/@me"),
            (r#""http://a.b/?k=it's&t=x", 1"#, r#""http://a.b/?…", 1"#),
            ("http://a.b/?next=http://u:p@c.d/", "http://a.b/?…"),
            ("http://a.b,https://u:p@c.d/e", "http://a.b,https://c.d/e"),
            ("http://a.b/ü?ä=ö\nnext", "http://a.b/ü?…\nnext"),
            ("http://", "http://"),
            ("ends with https://u:p@", "ends with https://"),
            ("really? me@a.b #1", "really? me@a.b #1"),
        ] {
            assert_eq!(scrub_with(text, &[]), want, "{text}");
        }
    }

    #[test]
    fn prune_keeps_the_newest_logs_and_other_files() {
        let dir = TestDir::new("prune");
        for name in [
            "komakit-20260103-000000-7.log",
            "komakit-20260101-000000-9.log",
            "komakit-20260102-000000-8.log",
            "komakit-20250101-000000-1.txt",
            "other.log",
        ] {
            File::create(dir.0.join(name)).expect("create file");
        }
        prune(&dir.0, 2);
        assert_eq!(
            dir.names(),
            [
                "komakit-20250101-000000-1.txt",
                "komakit-20260102-000000-8.log",
                "komakit-20260103-000000-7.log",
                "other.log",
            ]
        );
    }

    #[test]
    fn a_new_log_leaves_ten_even_if_the_old_names_are_from_the_future() {
        let dir = TestDir::new("future");
        for day in 10..25 {
            File::create(dir.0.join(format!("komakit-299901{day}-000000-1.log")))
                .expect("create file");
        }
        LogFile::create_in(&dir.0).expect("create log");
        let names = dir.names();
        assert_eq!(names.len(), KEEP_LOGS);
        let own = format!("-{}{SUFFIX}", std::process::id());
        assert!(names[0].ends_with(&own), "{names:?}");
    }

    #[test]
    fn events_reach_the_file_scrubbed_and_with_a_local_time() {
        let dir = TestDir::new("events");
        let log: &'static LogFile =
            Box::leak(Box::new(LogFile::create_in(&dir.0).expect("create log")));
        let subscriber = tracing_subscriber::registry().with(file_layer(log));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "sidecar", "loading https://a.b/c?token=secret");
        });
        let text = dir.log_text();
        assert!(
            text.ends_with(" INFO sidecar: loading https://a.b/c?…\n"),
            "{text}"
        );
        let time = text.split(' ').next().expect("time");
        let parsed = glib::DateTime::from_iso8601(time, None).expect("ISO 8601 time");
        let now = glib::DateTime::now_local().expect("now");
        assert!(now.difference(&parsed).as_seconds().abs() < 60, "{time}");
        assert_eq!(parsed.utc_offset(), now.utc_offset(), "{time}");
    }

    #[test]
    fn a_full_log_says_so_once_and_still_takes_crashes() {
        let dir = TestDir::new("full");
        let log = LogFile::create_in(&dir.0).expect("create log");
        log.written.store(MAX_LOG_BYTES - 6, Ordering::Relaxed);
        for event in ["fits1\n", "too much\n", "x\n"] {
            (&log).write_all(event.as_bytes()).expect("write");
        }
        log.write_crash("crash\n");
        assert_eq!(dir.log_text(), format!("fits1\n{FULL_NOTICE}crash\n"));
    }

    #[test]
    fn glib_messages_keep_their_level_and_domain() {
        let dir = TestDir::new("glib");
        let log: &'static LogFile =
            Box::leak(Box::new(LogFile::create_in(&dir.0).expect("create log")));
        let subscriber = tracing_subscriber::registry().with(file_layer(log));
        tracing::subscriber::with_default(subscriber, || {
            let domain = glib::LogField::new(glib::gstr!("GLIB_DOMAIN"), b"Gsk");
            let message = glib::LogField::new(glib::gstr!("MESSAGE"), b"bad \xff byte");
            log_glib_message(glib::LogLevel::Critical, &[domain, message]);
            log_glib_message(glib::LogLevel::Warning, &[]);
        });
        let text = dir.log_text();
        assert!(
            text.contains("ERROR gtk: Gsk: bad \u{fffd} byte\n"),
            "{text}"
        );
        assert!(text.contains(" WARN gtk: -: \n"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_the_logs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("modes");
        let logs = log_dir(&dir.0);
        LogFile::create_in(&logs).expect("create log");
        let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(&logs), 0o700);
        let file = fs::read_dir(&logs)
            .expect("read logs")
            .next()
            .expect("a log")
            .expect("entry");
        assert_eq!(mode(&file.path()), 0o600);
    }
}
