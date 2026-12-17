//! Work Time, native desktop. `cargo run` opens the window; `-- --snap out.png --scene history`
//! renders a surface headless.

#![forbid(unsafe_code)]

mod app;
mod wiring;

fn main() {
    rune::run(app::spec());
}

#[cfg(test)]
mod tests;
