//! Render the same single-page chart for both PNG and PDF, off the UI thread.
use crate::{locale::Locale, scene::*, Renderer};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use windows::Win32::{Graphics::Imaging::*, System::Com::*, UI::Shell::SHCreateMemStream};

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 1056;

pub fn lab_chart(rows: &[Value], lang: &str, pdf: bool) -> Result<Vec<u8>> {
    ensure!(
        (1..=2).contains(&rows.len()),
        "Expected one report or a comparison"
    );
    // SAFETY: this operation runs on the profile worker. Balance both S_OK
    // and S_FALSE after the renderer and encoder release their COM references.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: dropped on the same thread that initialized COM.
            unsafe { CoUninitialize() };
        }
    }
    let _guard = Apartment;
    let mut tr = Locale::new(lang);
    tr.update(&json!({"lang":lang}), false);
    let mut r = Renderer::new(WIDTH as i32, HEIGHT as i32)?;
    let mut f = Frame {
        w: 960.,
        h: 704.,
        scale: 1.5,
        ..Frame::default()
    };
    f.fill(rect(0., 0., 960., 704.), 0., Ink(0xff111113));
    f.text(
        rect(42., 20., 254., 46.),
        "Silune Lab",
        font(29).strong(),
        WHITE,
    );
    f.text(
        rect(310., 21., 608., 44.),
        tr.get("lab.chartSubtitle"),
        font(18).right(),
        MILK,
    );
    for (i, row) in rows.iter().enumerate() {
        let x = 42. + 446. * i as f32;
        let width = if rows.len() == 1 { 876. } else { 430. };
        f.fill(rect(x, 83., width, 526.), 20., Ink(0xff212124));
        let x = x + 21.;
        let w = width - 42.;
        let hz = row["active_events_per_second"]
            .as_f64()
            .map_or_else(|| "—".into(), |v| format!("{v:.1}"));
        f.text(rect(x, 94., w, 44.), hz, font(32).strong(), WHITE);
        f.text(
            rect(x, 134., w, 24.),
            tr.get("lab.chartFrequency"),
            font(14),
            SOFT,
        );
        let bins = ["to_1", "to_2", "to_4", "to_8", "to_16", "to_50", "over_50"]
            .map(|k| row[format!("bin_{k}_ms")].as_u64().unwrap_or_default());
        let peak = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
        let bw = w / 7.;
        for (j, &v) in bins.iter().enumerate() {
            let left = x + bw * j as f32;
            let h = (v as f32 / peak * 57.).max(1.);
            f.fill(rect(left + 3., 239. - h, bw - 6., h), 3., SOFT);
            f.text(
                rect(left, 218. - h, bw, 20.),
                v.to_string(),
                font(12).mid(),
                WHITE,
            );
            f.text(
                rect(left, 243., bw, 20.),
                ["≤1", "1–2", "2–4", "4–8", "8–16", "16–50", ">50"][j],
                font(12).mid(),
                SOFT,
            );
        }
        let count = |keys: &[&str]| {
            keys.iter()
                .filter_map(|&k| row[k].as_u64())
                .sum::<u64>()
                .to_string()
        };
        let val = |k: &str| {
            row[k]
                .as_f64()
                .map_or_else(|| "—".to_string(), |n| format!("{n:.2}"))
        };
        let vals = [
            format!(
                "{:.2}",
                row["duration_ms"].as_f64().unwrap_or_default() / 1000.
            ),
            row["moves"].to_string(),
            row["gaps_over_50_ms"].to_string(),
            val("p50_ms"),
            val("p95_ms"),
            val("p99_ms"),
            val("p999_ms"),
            count(&[
                "primary_presses",
                "middle_presses",
                "secondary_presses",
                "x1_presses",
                "x2_presses",
            ]),
            count(&["wheel_up", "wheel_down", "wheel_left", "wheel_right"]),
        ];
        for (j, num) in vals.iter().enumerate() {
            let y = 274. + j as f32 * 30.;
            f.line((x, y), (x + w, y), RULE, 1.);
            f.text(
                rect(x, y, w - 96., 30.),
                tr.list("lab.chartLabels", j),
                font(14),
                SOFT,
            );
            f.text(
                rect(x + w - 95., y, 95., 30.),
                num,
                font(14).right().strong(),
                WHITE,
            );
        }
        if let Some(t) = row["started_unix_ms"].as_i64() {
            let date = chrono::DateTime::from_timestamp_millis(t)
                .map_or_else(String::new, |d| d.format("%Y-%m-%d %H:%M UTC").to_string());
            let mut setup = date;
            if row["mouse_slot"].is_number() {
                setup.push_str(&format!(
                    "   ·   {} {}   ·   {}×{}   ·   {}% \n{}×{}   ·   {}%   ·   {}",
                    tr.list("lab.fields", 0),
                    row["mouse_slot"],
                    row["display_width_px"],
                    row["display_height_px"],
                    row["scale_pct"],
                    row["viewport_width_css"],
                    row["viewport_height_css"],
                    row["editor_zoom_pct"],
                    if row["fullscreen"] == true {
                        tr.list("lab.fields", 6)
                    } else {
                        tr.get("lab.windowed")
                    }
                ));
            }
            f.text(rect(x, 548., w, 50.), setup, font(12).wrap(), MUTED);
        } else {
            f.text(
                rect(x, 548., w, 50.),
                tr.get("lab.privacy"),
                font(13).wrap(),
                MUTED,
            );
        }
    }
    f.text(
        rect(44., 620., 872., 65.),
        tr.get("lab.chartNote"),
        font(15).wrap(),
        SOFT,
    );
    r.render(&f)?;
    let bytes = encode(r.pixels(), WIDTH, HEIGHT, pdf)?;
    Ok(if pdf { document(&bytes) } else { bytes })
}
/// Encode a bounded BGRA test frame or report on a COM-initialized thread.
pub fn png(bgra: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    encode(bgra, w, h, false)
}
fn encode(bgra: &[u8], w: u32, h: u32, jpeg: bool) -> Result<Vec<u8>> {
    ensure!(
        (1..=4096).contains(&w) && (1..=4096).contains(&h) && bgra.len() == (w * h * 4) as usize,
        "Invalid chart dimensions"
    );
    let mut bgr = Vec::with_capacity((w * h * 3) as usize);
    for pixel in bgra.chunks_exact(4) {
        bgr.extend_from_slice(&pixel[..3]);
    }
    // SAFETY: WIC copies the bounded RGB plane before the stream is read.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(None).context("Create chart stream")?;
        let container = if jpeg {
            GUID_ContainerFormatJpeg
        } else {
            GUID_ContainerFormatPng
        };
        let encoder = wic.CreateEncoder(&container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut output, mut options) = (None, None);
        encoder.CreateNewFrame(&mut output, &mut options)?;
        let frame = output.context("Create chart frame")?;
        frame.Initialize(options.as_ref())?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        ensure!(
            format == GUID_WICPixelFormat24bppBGR,
            "Unexpected chart format"
        );
        frame.WritePixels(h, w * 3, &bgr)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        ensure!((1..=8_388_608).contains(&stat.cbSize), "Oversized chart");
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut data = vec![0; stat.cbSize as usize];
        let mut n = 0;
        stream
            .Read(data.as_mut_ptr().cast(), data.len() as u32, Some(&mut n))
            .ok()?;
        ensure!(n as usize == data.len(), "Incomplete chart");
        Ok(data)
    }
}

fn document(jpeg: &[u8]) -> Vec<u8> {
    let mut buffer = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    let commands = "q 720 0 0 528 0 0 cm /Chart Do Q\n";
    for (i,obj) in [
      "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
      "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into(),
      "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 720 528] /Resources << /XObject << /Chart 5 0 R >> >> /Contents 4 0 R >>".into(),
      format!("<< /Length {} >>\nstream\n{commands}endstream",commands.len()),
      format!("<< /Type /XObject /Subtype /Image /Width {WIDTH} /Height {HEIGHT} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream",jpeg.len())
    ].iter().enumerate(){
       offsets.push(buffer.len());
       buffer.extend(format!("{} 0 obj\n{obj}\n",i+1).bytes());
       if i==4{buffer.extend(jpeg);buffer.extend(b"\nendstream\n");}
       buffer.extend(b"endobj\n");
    }
    let table = buffer.len();
    buffer.extend(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        buffer.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    buffer
        .extend(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n").bytes());
    buffer
}
