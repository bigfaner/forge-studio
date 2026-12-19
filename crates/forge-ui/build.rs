fn main() {
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if !windows {
        return;
    }
    if winresource::WindowsResource::new()
        .set_icon("assets/studio-icon.ico")
        .compile()
        .is_err()
    {
        std::process::exit(1);
    }
}
