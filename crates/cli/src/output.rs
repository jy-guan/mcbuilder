//! Writes to the standard streams. A reader that goes away, such as `head`, must end the program
//! quietly, where `println!` would panic.

use std::io::{self, Write};

/// A line on standard output. It does not report a failure to write it.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

/// A line on standard error, which there is nowhere to report on.
macro_rules! complain {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

pub(crate) use {complain, say};

/// Writes the result of a command. Returns `false` if that failed for any reason, unless the reader
/// went away.
pub(crate) fn print(text: &str) -> bool {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            complain!("error: cannot write the results: {error}");
            false
        }
        _ => true,
    }
}
