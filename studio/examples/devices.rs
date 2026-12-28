use silune_studio::mf;
fn main() -> anyhow::Result<()> {
    let _runtime = mf::MediaRuntime::start()?;
    for (video, hw) in [(true, true), (true, false), (false, false)] {
        for activation in mf::encoders(video, hw)? {
            println!(
                "{} HW={} {}",
                if video { "H.264" } else { "AAC" },
                hw,
                mf::name(&activation)
            );
        }
    }
    Ok(())
}
