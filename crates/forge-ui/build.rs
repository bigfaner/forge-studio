fn main() {
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if !windows {
        return;
    }
    if let Err(error) = winresource::WindowsResource::new()
        .set_icon("assets/studio-icon.ico")
        .compile()
    {
        use std::io::Write as _;
        let _ = writeln!(
            std::io::stderr(),
            "forge-ui winresource compile failed: {error}"
        );
        std::process::exit(1);
    }
}
