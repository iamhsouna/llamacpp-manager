//! Terminal output: colors, symbols, banner, helpers.

use console::{style, StyledObject, Term};

/// Reset / style escape codes used in the banner.
pub const RESET: &str = "\x1b[0m";
pub const BOLD: &str = "\x1b[1m";
pub const DIM: &str = "\x1b[2m";

pub fn ok(msg: &str) -> String {
    format!("  {}  {}", style("✔").green().bold(), msg)
}

pub fn err(msg: &str) -> String {
    format!("  {}  {}", style("✖").red().bold(), msg)
}

pub fn warn(msg: &str) -> String {
    format!("  {}  {}", style("⚠").yellow().bold(), msg)
}

pub fn info(msg: &str) -> String {
    format!("  {}  {}", style("ℹ").cyan().bold(), msg)
}

pub fn step(msg: &str) -> String {
    format!("  {}  {}", style("→").magenta().bold(), msg)
}

pub fn divider() -> String {
    format!(
        "  {}",
        style("────────────────────────────────────────────────").dim()
    )
}

pub fn section(title: &str) -> String {
    format!("  {}", style(title).white().bold())
}

pub fn magenta<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).magenta()
}

pub fn green<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).green()
}

pub fn red<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).red()
}

pub fn yellow<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).yellow()
}

pub fn cyan<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).cyan()
}

pub fn dim<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).dim()
}

pub fn bold_str<S: AsRef<str>>(s: S) -> StyledObject<String> {
    style(s.as_ref().to_string()).bold()
}

pub fn banner() -> Vec<String> {
    let art = [
        "  ██╗     ██╗      █████╗ ███╗   ███╗ █████╗ ",
        "  ██║     ██║     ██╔══██╗████╗ ████║██╔══██╗",
        "  ██║     ██║     ███████║██╔████╔██║███████║",
        "  ██║     ██║     ██╔══██║██║╚██╔╝██║██╔══██║",
        "  ███████╗███████╗██║  ██║██║ ╚═╝ ██║██║  ██║",
        "  ╚══════╝╚══════╝╚═╝  ╚═╝╚═╝     ╚═╝╚═╝  ╚═╝",
    ];
    let mut out = Vec::with_capacity(art.len() + 2);
    for line in art {
        out.push(format!("{}", style(line).magenta().bold()));
    }
    out.push(String::new());
    out.push(format!(
        "  {}",
        style("llamacpp-manager — a llama.cpp swiss-army knife").dim()
    ));
    out.push(String::new());
    out
}

pub fn term() -> Term {
    Term::stderr()
}

#[macro_export]
macro_rules! print_ok    { ($($arg:tt)*) => { println!("{}", $crate::output::ok(&format!($($arg)*))); }; }
#[macro_export]
macro_rules! print_err   { ($($arg:tt)*) => { println!("{}", $crate::output::err(&format!($($arg)*))); }; }
#[macro_export]
macro_rules! print_warn  { ($($arg:tt)*) => { println!("{}", $crate::output::warn(&format!($($arg)*))); }; }
#[macro_export]
macro_rules! print_info  { ($($arg:tt)*) => { println!("{}", $crate::output::info(&format!($($arg)*))); }; }
#[macro_export]
macro_rules! print_step  { ($($arg:tt)*) => { println!("{}", $crate::output::step(&format!($($arg)*))); }; }
