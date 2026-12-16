mod app;
mod ccat;
mod config;
mod gfx;
mod hub;
mod kindle;
mod local;
mod look;
mod mock;
mod net;
mod output;
mod player;
mod screens;
mod servers;
mod shelf;
mod sound;
mod store;
mod stream;
#[cfg(test)]
mod tests;
mod tls;
mod window;

fn start(s: window::Start) -> Result<(), String> {
    kindle::let_go_of_everything();
    kindle::step_down();
    window::run(s)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("mockups") => mock::run(std::path::Path::new(args.get(2).map_or("docs/mockups", |s| s))),
        None => start(window::Start::Show),
        Some("background") => start(window::Start::Hidden),
        Some("handover") => {
            kindle::let_go_of_everything();
            window::handover()
        }
        Some("open") => args
            .get(2)
            .and_then(|k| shelf::unhex(k))
            .ok_or("That isn't a book.".into())
            .and_then(|k| start(window::Start::Open(k))),
        Some("ctl") => {
            window::ask(&args[2..].join(" ")).map(|r| println!("{r}")).ok_or("Jellied Eel isn't running.".into())
        }
        Some("icon") => mock::icon(std::path::Path::new(args.get(2).map_or("icon.png", |s| s))),
        Some("stop") => {
            window::stop();
            Ok(())
        }
        Some("version") => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err("usage: jellied-eel [background | handover | open ID | ctl COMMAND | stop | version | mockups [DIR]]"
            .into()),
    };
    if let Err(e) = result {
        eprintln!("jellied-eel: {e}");
        std::process::exit(1);
    }
}
