use super::*;
use std::path::Path;
fn add(book: &mut Book, label: &str, media: Media) -> Id {
    book.change(Edit::Source {
        name: label.into(),
        media,
    })
    .unwrap();
    book.active().unwrap().sources.last().unwrap().id
}
fn scene(book: &mut Book, name: &str) -> Id {
    book.change(Edit::Scene { name: name.into() }).unwrap();
    book.active().unwrap().selected
}
fn place(book: &mut Book, item: Item) -> Id {
    book.change(Edit::Place { item }).unwrap();
    book.scene().unwrap().layers.last().unwrap().id
}

#[test]
fn ten_scenes_reference_two_inputs_exactly_once_and_do_not_open_them() {
    let mut b = Book::default();
    let cam = add(&mut b, "Camera", Media::Camera { device: [7; 32] });
    let primary = add(&mut b, "Game", Media::Capture);
    let list = (0..10)
        .map(|id| {
            let key = scene(&mut b, &format!("Live {id}"));
            place(&mut b, Item::Source { id: primary });
            place(&mut b, Item::Source { id: cam });
            key
        })
        .collect::<Vec<_>>();
    scene(&mut b, "Multiview");
    for id in list {
        place(&mut b, Item::Scene { id });
    }
    let p = b.program().unwrap();
    assert_eq!(p.sources.len(), 2);
    assert_eq!(p.scenes.len(), 11);
    assert_eq!(p.inputs().unwrap(), (1, 1));
    assert_eq!(p.draws().unwrap().len(), 20);
    assert!(p.requires_capture());
    let json = serde_json::to_string(&b).unwrap();
    assert!(!json.contains("handle"));
    serde_json::from_str::<Book>(&json)
        .unwrap()
        .validate()
        .unwrap();
}

#[test]
fn reject_indirect_cycles_and_missing_references_in_an_unselected_collection() {
    let mut b = Book::default();
    let a = scene(&mut b, "A");
    let id = scene(&mut b, "B");
    place(&mut b, Item::Scene { id: a });
    b.change(Edit::Select { id: a }).unwrap();
    let snapshot = b.clone();
    assert!(b
        .change(Edit::Place {
            item: Item::Scene { id }
        })
        .is_err());
    assert_eq!(snapshot, b);
    assert!(b
        .change(Edit::Place {
            item: Item::Scene { id: a }
        })
        .is_err());
    assert!(b.change(Edit::RemoveScene { id: a }).is_err());
    b.change(Edit::Collection {
        name: "Other".into(),
    })
    .unwrap();
    b.collections[0].scenes.last_mut().unwrap().layers[0].item = Item::Source { id: 123 };
    assert!(b.validate().is_err());
}
#[test]
fn locked_group_and_invalid_crop_cannot_modify_a_saved_scene() {
    let mut b = Book::default();
    let src = add(&mut b, "Ink", Media::Color { rgb: 0x171717 });
    let p = place(&mut b, Item::Source { id: src });
    let q = place(&mut b, Item::Source { id: src });
    b.change(Edit::Group { ids: vec![p, q] }).unwrap();
    b.change(Edit::Lock { id: p }).unwrap();
    let prev = b.clone();
    assert!(b.change(Edit::RemoveLayer { id: q }).is_err());
    assert!(b
        .change(Edit::Transform {
            id: q,
            pose: Pose::default()
        })
        .is_err());
    assert!(b
        .change(Edit::Replace {
            id: src,
            name: "new".into(),
            media: Media::Color { rgb: 0 }
        })
        .is_err());
    assert_eq!(b, prev);
    b.change(Edit::Lock { id: q }).unwrap();
    let invalid = Pose {
        left: 6000,
        right: 4000,
        ..Default::default()
    };
    assert!(b
        .change(Edit::Transform {
            id: q,
            pose: invalid
        })
        .is_err());
    b.change(Edit::Nudge {
        id: p,
        dx: 400,
        dy: -200,
    })
    .unwrap();
    assert!(b
        .scene()
        .unwrap()
        .layers
        .iter()
        .all(|l| l.pose.x == 400 && l.pose.y == -200));
}
#[test]
fn atomic_restart_rejects_stale_saves_and_preserves_a_bad_file() {
    let dir = tempfile::tempdir().unwrap();
    let read = |path: &Path| std::fs::read(path.join("scenes-v1.json")).unwrap();
    let mut a = Store::open(dir.path()).unwrap();
    let mut b = Store::open(dir.path()).unwrap();
    a.save(
        0,
        Edit::Scene {
            name: "Private".into(),
        },
    )
    .unwrap();
    let bytes = read(dir.path());
    assert!(b
        .save(
            0,
            Edit::Scene {
                name: "Stale".into()
            }
        )
        .is_err());
    assert!(a
        .save(
            0,
            Edit::Scene {
                name: "Stale".into()
            }
        )
        .is_err());
    assert_eq!(read(dir.path()), bytes);
    assert_eq!(Store::open(dir.path()).unwrap().book(), a.book());
    std::fs::write(dir.path().join("scenes-v1.json"), b"{").unwrap();
    assert!(Store::open(dir.path()).is_err());
    assert!(a.save(1, Edit::Scene { name: "x".into() }).is_err());
    assert_eq!(read(dir.path()), b"{");
}

fn video() -> crate::video::Video {
    crate::video::Video {
        width: 640,
        height: 360,
        kbps: 3000,
        fps: 30,
        encoder: crate::video::Acceleration::Software,
    }
}

#[test]
#[ignore = "WIC, Media Foundation and a D3D11 device"]
fn mix_video_still_text_color_and_slides_in_a_real_silent_recording() -> anyhow::Result<()> {
    use crate::{
        gpu,
        library::scene_video::{Input, Pictures},
        mf::MediaRuntime,
        mux::Movie,
        recorder::{Recorder, Settings},
        session,
    };
    use anyhow::Context;
    let _runtime = MediaRuntime::start()?;
    let device = gpu::Device::new(
        gpu::adapters()?
            .into_iter()
            .next()
            .context("Adapter required")?,
    )?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Source.mp4");
    let dest = dir.path().join("Scene.mp4");
    let still = dir.path().join("Photograph.png");
    std::fs::write(
        &still,
        include_bytes!("../../../media/studio-editor-ru.png"),
    )?;
    session::reference(
        session::Pipeline::create(video(), None)?,
        3,
        1,
        Movie::create(&path)?,
    )?;
    let mut b = Book::default();
    let card = add(&mut b, "Matte", Media::Color { rgb: 0x961216 });
    place(&mut b, Item::Source { id: card });
    let film = add(
        &mut b,
        "Footage",
        Media::Video {
            path: path.clone(),
            repeat: true,
        },
    );
    let picture = add(
        &mut b,
        "Overlay",
        Media::Image {
            path: still.clone(),
        },
    );
    let list = add(
        &mut b,
        "Deck",
        Media::Slideshow {
            paths: vec![still.clone(), still],
            seconds: 1,
        },
    );
    let title = add(
        &mut b,
        "Text",
        Media::Text {
            text: "Silune — Сцена".into(),
            rgb: 0xffffff,
            size: 86,
        },
    );
    for (i, id) in [film, picture, list].into_iter().enumerate() {
        let id = place(&mut b, Item::Source { id });
        b.change(Edit::Transform {
            id,
            pose: Pose {
                x: (i as i32 % 2) * 5000,
                y: (i as i32 / 2) * 5000,
                width: 5000,
                height: 5000,
                ..Pose::default()
            },
        })?;
    }
    place(&mut b, Item::Source { id: title });
    let root = b.scene()?.id;
    scene(&mut b, "Live");
    place(&mut b, Item::Scene { id: root });
    let show = b.program()?;
    assert!(!show.requires_capture());
    let mut v = Player::start(&device, &show, None, None, false, (640, 360, 30))?;
    assert!(v
        .preview(&device, (640, 360))?
        .starts_with("data:image/jpeg;base64,"));
    let first = v.compose(&device, 0)?;
    let (_, pixels) = super::paint::read(&device, &first)?;
    let pixel = |x: usize, y: usize| &pixels[(640 * y + x) * 4..(640 * y + x) * 4 + 3];
    assert_eq!(pixel(596, 346), [22, 18, 150]);
    assert_ne!(pixel(72, 260), [22, 18, 150]);
    assert_ne!(pixel(512, 80), [22, 18, 150]);
    assert!(pixels[265 * 640 * 4..330 * 640 * 4]
        .chunks_exact(4)
        .any(|p| p[0] > 240 && p[1] > 240 && p[2] > 240));
    drop(v);
    let settings = Settings {
        capture: Default::default(),
        display_key: None,
        crop_size: None,
        target: None,
        scene: Some(Box::new(show)),
        overlay: Default::default(),
        video: video(),
        crop: None,
        cursor: false,
        sources: vec![],
        mix_only: false,
        adapter: None,
        gpu: None,
        headphones: None,
    };
    let mut rec = Recorder::start(settings, Movie::create(&dest)?)?;
    for end in [45, 90] {
        while rec.stats().frames < end {
            let d = rec.step()?;
            std::thread::sleep(d);
        }
        if end == 45 {
            rec.pause()?;
            rec.resume()?;
        }
    }
    let (m, stats) = rec.finish()?;
    eprintln!(
        "Scene fixture {} frames, {} missed, {} ms",
        stats.frames, stats.missed, stats.elapsed_ms
    );
    assert!(!stats.overlay_lost && stats.frames == 90);
    drop(m);
    let input = Input::file(std::fs::File::open(&dest)?)?;
    let mut read = Pictures::open(&input, 0, 640)?;
    let pixels = &read.at(4_000_000)?.bgra;
    let i = 4 * (640 * 346 + 596);
    assert!(
        pixels[i + 2] > 130 && pixels[i] < 45 && pixels[i + 1] < 45,
        "{:?}",
        &pixels[i..i + 4]
    );
    if std::env::var_os("SILUNE_KEEP_FIXTURE_OUTPUT").is_some() {
        eprintln!("Scene QA {}", dir.keep().display());
    }
    Ok(())
}

#[test]
fn files_cannot_request_network_devices_or_code() {
    for s in [
        r"\\example\files\sample.jpg",
        r"C:\a\..\asset.png",
        r"C:\image.png:key.png",
        r"C:\app.exe",
        r"\\.\pipe\image.bmp",
        "https://example.com/image.jpg",
    ] {
        let mut b = Book::default();
        assert!(b
            .change(Edit::Source {
                name: "Test".into(),
                media: Media::Image { path: s.into() }
            })
            .is_err());
    }
}

#[test]
#[ignore = "WIC and a D3D11 device"]
fn losing_a_private_mask_blacks_out_the_entire_canvas() -> anyhow::Result<()> {
    use crate::{gpu, mf::MediaRuntime};
    use anyhow::Context;
    let _runtime = MediaRuntime::start()?;
    let device = gpu::Device::new(
        gpu::adapters()?
            .into_iter()
            .next()
            .context("Adapter required")?,
    )?;
    let folder = tempfile::tempdir()?;
    let first = folder.path().join("first.png");
    let missing = folder.path().join("missing.png");
    std::fs::write(
        &first,
        include_bytes!("../../../media/studio-editor-ru.png"),
    )?;
    let mut b = Book::default();
    let red = add(&mut b, "Private", Media::Color { rgb: 0xff0000 });
    place(&mut b, Item::Source { id: red });
    let mask = add(
        &mut b,
        "Partial mask",
        Media::Slideshow {
            paths: vec![first, missing],
            seconds: 1,
        },
    );
    let top = place(&mut b, Item::Source { id: mask });
    b.change(Edit::Transform {
        id: top,
        pose: Pose {
            width: 5000,
            ..Default::default()
        },
    })?;
    let mut player = Player::start(&device, &b.program()?, None, None, false, (128, 72, 30))?;
    let (_, pixels) = paint::read(&device, &player.compose(&device, 0)?)?;
    assert!(pixels.chunks_exact(4).any(|p| p[..3] == [0, 0, 255]));
    assert!(pixels.chunks_exact(4).any(|p| p[1] > 0));
    for _ in 0..200 {
        let _ = player.compose(&device, 1200)?;
        if player.status().2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(player.status(), (false, false, true));
    for ms in [1300, 2200, 5000] {
        let (_, pixels) = paint::read(&device, &player.compose(&device, ms)?)?;
        assert!(pixels.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]));
    }
    Ok(())
}

#[test]
#[ignore = "One live D3D11 draw per variant and WIC"]
fn grade_matte_key_and_user_lut_are_applied_before_output() -> anyhow::Result<()> {
    use crate::{gpu, mf::MediaRuntime};
    use anyhow::Context;
    let _runtime = MediaRuntime::start()?;
    let device = gpu::Device::new(
        gpu::adapters()?
            .into_iter()
            .next()
            .context("Adapter required")?,
    )?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.cube");
    std::fs::write(
        &path,
        "LUT_3D_SIZE 2\n0 0 0\n0 1 0\n0 0 1\n0 1 1\n1 0 0\n1 1 0\n1 0 1\n1 1 1\n",
    )?;
    let mut scene = Book::default();
    let mut id = 0;
    for (name, rgb) in [("Red", 0xff0000), ("Green", 0x00ff00)] {
        let src = add(&mut scene, name, Media::Color { rgb });
        id = place(&mut scene, Item::Source { id: src });
    }
    let mut check = |effects: Effects| -> anyhow::Result<([u8; 3], [u8; 3])> {
        scene.change(Edit::Transform {
            id,
            pose: Pose {
                fit: Fit::Stretch,
                effects,
                ..Default::default()
            },
        })?;
        let mut p = Player::start(&device, &scene.program()?, None, None, false, (128, 72, 30))?;
        let (_, pixels) = paint::read(&device, &p.compose(&device, 0)?)?;
        let j = 4 * (36 * 128 + 64);
        Ok((pixels[0..3].try_into()?, pixels[j..j + 3].try_into()?))
    };
    assert_eq!(check(Effects::default())?.1, [0, 255, 0]);
    assert_eq!(
        check(Effects {
            mask: Mask::Ellipse,
            ..Default::default()
        })?,
        ([0, 0, 255], [0, 255, 0])
    );
    assert_eq!(
        check(Effects {
            key: Some(0x00ff00),
            ..Default::default()
        })?
        .1,
        [0, 0, 255]
    );
    assert_eq!(
        check(Effects {
            lut: Some(path),
            ..Default::default()
        })?
        .1,
        [255, 0, 0]
    );
    let extension=crate::filter::compile(br#"{"version":1,"name":"Swap G/B","operations":[{"kind":"matrix","rows":[[1,0,0,0],[0,0,1,0],[0,1,0,0]]}]}"#)?;
    assert_eq!(
        check(Effects {
            grade: Some(extension),
            ..Default::default()
        })?
        .1,
        [255, 0, 0]
    );
    let gray = check(Effects {
        saturation: -100,
        ..Default::default()
    })?
    .1;
    assert!(gray.iter().all(|v| (181..=183).contains(v)));
    let picture = dir.path().join("mask.png");
    std::fs::write(
        &picture,
        include_bytes!("../../../media/studio-editor-ru.png"),
    )?;
    let masked = check(Effects {
        matte: Some(picture),
        ..Default::default()
    })?
    .0;
    assert!(
        masked[0] == 0 && masked[1] > 0 && masked[2] > 0,
        "{masked:?}"
    );
    Ok(())
}

#[test]
#[ignore = "Live D3D11 transition clock and resource retention"]
fn hundred_transfers_are_atomic_share_tracks_and_drop_outgoing_layers() -> anyhow::Result<()> {
    use crate::{gpu, mf::MediaRuntime};
    use anyhow::Context;
    let _runtime = MediaRuntime::start()?;
    let gpu = gpu::Device::new(
        gpu::adapters()?
            .into_iter()
            .next()
            .context("Adapter required")?,
    )?;
    let mut b = Book::default();
    let red = add(&mut b, "Red", Media::Color { rgb: 0xff0000 });
    place(&mut b, Item::Source { id: red });
    let a = b.program()?;
    let blue = add(&mut b, "Blue", Media::Color { rgb: 0x0000ff });
    let layer = place(&mut b, Item::Source { id: blue });
    b.change(Edit::Transform {
        id: layer,
        pose: Pose {
            fit: Fit::Stretch,
            ..Default::default()
        },
    })?;
    let c = b.program()?;
    let mut p = Player::start(&gpu, &a, None, None, false, (128, 72, 30))?;
    let mut time = 0;
    let sample = |p: &mut Player, t, x: usize| -> anyhow::Result<[u8; 3]> {
        let (_, v) = paint::read(&gpu, &p.compose(&gpu, t)?)?;
        let i = 4 * (36 * 128 + x);
        Ok(v[i..i + 3].try_into()?)
    };
    let (a_pixel, c_pixel) = ([0, 0, 255], [255, 0, 0]);
    assert_eq!(sample(&mut p, time, 75)?, a_pixel);
    let mut bad = a.clone();
    bad.sources[0].media = Media::Image {
        path: tempfile::tempdir()?.path().join("missing.png"),
    };
    assert!(p
        .take(&gpu, &bad, None, None, Transition::default(), 0)
        .is_err());
    assert_eq!(sample(&mut p, time, 75)?, a_pixel);
    for i in 0..100 {
        let (target, from, to, size) = if i % 2 == 0 {
            (&c, a_pixel, c_pixel, 2)
        } else {
            (&a, c_pixel, a_pixel, 1)
        };
        let kind = [Switch::Cut, Switch::Fade, Switch::Slide, Switch::Stinger][i % 4];
        let fx = Transition {
            kind,
            ms: 200,
            ..Default::default()
        };
        p.take(&gpu, target, None, None, fx.clone(), time)?;
        assert_eq!(
            sample(&mut p, time, 64)?,
            if kind == Switch::Cut { to } else { from }
        );
        if kind != Switch::Cut {
            assert!(p.take(&gpu, target, None, None, fx, time).is_err());
            assert_eq!(p.track_count(), 2);
        }
        let mid = sample(&mut p, time + 100, 31)?;
        match kind {
            Switch::Cut => assert_eq!(mid, to),
            Switch::Fade => assert!(
                mid[0].abs_diff(128) <= 1 && mid[1] == 0 && mid[2].abs_diff(128) <= 1,
                "{mid:?}"
            ),
            Switch::Slide => {
                assert_eq!(mid, from);
                assert_eq!(sample(&mut p, time + 100, 95)?, to);
            }
            Switch::Stinger => assert!(mid[1] > 10 && mid[0].abs_diff(mid[2]) < 10),
        }
        time += 200;
        assert_eq!(sample(&mut p, time, 34)?, to);
        assert_eq!(p.track_count(), size);
    }
    Ok(())
}
