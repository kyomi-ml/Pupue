mod actions;
mod canvas;
mod fields;
mod glass;
mod keys;
mod model;
mod native;
mod paint;
pub use native::run;

/// Open the media panel independently of the hardware session. No source
/// is selected and no audio or capture permission is inherited.
pub fn launch() -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    std::process::Command::new(std::env::current_exe()?)
        .arg("--studio")
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    Ok(())
}

/// Render the actual panel at a fixed DPI with no source selected. Used
/// by visual tests without opening a window, hardware or a device profile.
pub fn preview(
    dir: &std::path::Path,
    ru: bool,
    scale: f32,
    glass: bool,
) -> anyhow::Result<(i32, i32, Vec<u8>)> {
    let m = model::Model::new(dir, ru)?;
    let (w, h) = (
        (paint::WIDTH * scale).round() as i32,
        (paint::HEIGHT * scale).round() as i32,
    );
    let mut c = canvas::Canvas::new(w, h, scale, glass)?;
    paint::draw(&mut c, &m, None)?;
    Ok((w, h, c.pixels()))
}
