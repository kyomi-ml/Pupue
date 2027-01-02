use super::*;
use std::fs::{create_dir_all, write};

fn wait(scan: &mut Library) -> Result<()> {
    let start = Instant::now();
    while !scan.poll()? {
        ensure!(start.elapsed() < Duration::from_secs(5), "Scan timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn local_manifests_require_game_then_executable_and_keep_absolute_paths_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let steam = root.join("steam");
    let other = root.join("second library");
    let apps = other.join("steamapps");
    let epic = root.join("epic");
    let install = apps.join(r"common\example");
    let bin = install.join(r"Example\Binaries\Win64");
    let epic_game = root.join("EpicGame");
    for path in [
        steam.join("steamapps"),
        epic.clone(),
        bin.clone(),
        epic_game.clone(),
    ] {
        create_dir_all(path)?;
    }
    write(
        steam.join(r"steamapps\libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\"1\"\n{{\n\"path\" {}\n}}\n}}",
            json!(other)
        ),
    )?;
    write(
        apps.join("appmanifest_1.acf"),
        "\"AppState\"\n{\n\"name\" \"A Demo\"\n\"installdir\" \"example\"\n}",
    )?;
    write(
        apps.join("appmanifest_2.acf"),
        "\"name\" \"Invalid\"\n\"installdir\" \"..\"",
    )?;
    write(apps.join("appmanifest_3.acf"), vec![b'X'; 260 * 1024])?;
    write(bin.join("Game.exe"), b"synthetic")?;
    write(install.join("Launcher.exe"), b"synthetic")?;
    write(bin.join("file.exe.txt"), b"synthetic")?;
    write(epic_game.join("Play.exe"), b"synthetic")?;
    write(
        epic.join("installed.item"),
        json!({"DisplayName":"B Demo", "InstallLocation":epic_game,
        "LaunchExecutable":"Play.exe"})
        .to_string(),
    )?;
    write(
        epic.join("bad.item"),
        json!({"DisplayName":"Escape", "InstallLocation":epic_game,
        "LaunchExecutable":r"..\EpicGame\Play.exe"})
        .to_string(),
    )?;
    let stopped = AtomicBool::new(false);
    let games = installed::catalog(Some(steam), Some(epic), &stopped);
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].store, "Steam");
    assert_eq!(games[1].store, "Epic Games");
    assert_eq!(executables(&games[1], &stopped).len(), 1);
    let mut watch = Watch::new(root);
    watch.initialize();
    watch.games.replace(Page::Installed(games))?;
    let items = watch.games.view();
    assert!(!items.to_string().contains("second library"));
    let id = items["items"][0]["token"].as_u64().unwrap();
    assert!(watch.games.image(id).is_err());
    watch.discover(Some(id))?;
    assert!(watch.delay().is_some() && watch.capture_delay().is_none());
    assert!(watch.discover(Some(id)).is_err());
    wait(&mut watch.games)?;
    assert!(watch.delay().is_none());
    let files = watch.games.view();
    assert_eq!(files["files"].as_array().unwrap().len(), 2);
    assert!(!files.to_string().contains("second library"));
    assert!(watch.games.image(id).is_err());
    let token = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["app"] == r"Example\Binaries\Win64\Game.exe")
        .unwrap()["token"]
        .as_u64()
        .unwrap();
    let mut model = Model::new(root, false)?;
    model.crop = Some(Crop {
        x: 5,
        y: 5,
        width: 10,
        height: 10,
    });
    model.mic = true;
    model.sound = Sound::Output;
    let opts = json!({"name":"A Demo","fullscreen":true,"delay":2,"away":10,"audio":false,
        "enabled":false,"profile":{"replay":{"seconds":30,"storage":"ssd","also_record":false}}});
    watch.add_game(&model, token, serde_json::from_value(opts)?)?;
    assert!(watch.games.image(token).is_err());
    assert!(watch.games.view().is_null() && watch.delay().is_none());
    let stored = Book::load(&watch.path)?;
    let rule = &stored.rules[0];
    assert!(rule.image.ends_with(r"\Example\Binaries\Win64\Game.exe"));
    assert!(!rule.choices.audio && !rule.enabled() && rule.choices.fullscreen);
    assert_eq!(
        rule.replay,
        Some(Options {
            seconds: 30,
            ..Options::default()
        })
    );
    assert!(rule.crop.is_none() && model.crop.is_some() && model.mic);
    Ok(())
}

#[test]
fn replacement_between_discovery_and_consent_requires_reselection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let apps = dir.path().join("steamapps");
    let folder = apps.join(r"common\Synthetic");
    create_dir_all(&folder)?;
    let path = folder.join("Demo.exe");
    write(&path, b"initial")?;
    write(
        apps.join("appmanifest_1.acf"),
        "\"name\" \"Synthetic\"\n\"installdir\" \"Synthetic\"",
    )?;
    // Use the real catalog for the canonical drive and directory spelling.
    // The Windows temp path can differ in case or use a short directory name.
    let stop = AtomicBool::new(false);
    let mut games = installed::catalog(Some(dir.path().canonicalize()?), None, &stop);
    assert_eq!(games.len(), 1);
    let game = games.remove(0);
    let mut scan = Library::default();
    let files = executables(&game, &stop);
    assert_eq!(files.len(), 1);
    scan.replace(Page::Files(game, files))?;
    let token = scan.first;
    assert!(scan.image(token)?.ends_with("Demo.exe"));
    let replacement = folder.join("replacement.exe");
    write(&replacement, b"new")?;
    std::fs::rename(replacement, &path)?;
    let error = scan.image(token).unwrap_err();
    assert!(error.to_string().contains("Game executable changed"));
    Ok(())
}

#[test]
fn cancelled_discovery_never_repopulates_picker() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut scan = Library::default();
    scan.replace(Page::Installed(vec![Game {
        name: "Synthetic".into(),
        folder: dir.path().to_owned(),
        store: "Steam",
        launch: None,
    }]))?;
    scan.discover(Some(scan.first))?;
    scan.clear();
    assert!(scan.view().is_null());
    wait(&mut scan)?;
    assert!(scan.delay().is_none() && scan.view().is_null());
    Ok(())
}
