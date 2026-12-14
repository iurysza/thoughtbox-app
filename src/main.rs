//! Thin binary entrypoint delegating to [`thoughtbox::app::run_cli`].

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--smoke-live-autocomplete") {
        let visible = args.any(|a| a == "--visible");
        thoughtbox::autocomplete::run_live_autocomplete_smoke(visible);
        return;
    }
    thoughtbox::app::run_cli();
}
