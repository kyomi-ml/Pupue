//! Locate MP4 audio track headers in file order. The source reader can
//! enumerate mutually exclusive streams in a different order than the file.
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug)]
struct Atom {
    at: u64,
    payload: u64,
    end: u64,
}
fn children(
    r: &mut (impl Read + Seek),
    from: u64,
    end: u64,
    find: &[u8; 4],
    max: usize,
) -> Result<Vec<Atom>> {
    let mut at = from;
    let mut list = Vec::new();
    let mut steps = 0;
    while end - at >= 8 {
        steps += 1;
        ensure!(steps <= 4096, "Too many media boxes");
        r.seek(SeekFrom::Start(at))?;
        let mut four = [0; 4];
        r.read_exact(&mut four)?;
        let mut tag = [0; 4];
        r.read_exact(&mut tag)?;
        let (header, len) = match u32::from_be_bytes(four) {
            0 => (8, end - at),
            1 => {
                let mut eight = [0; 8];
                r.read_exact(&mut eight)?;
                (16, u64::from_be_bytes(eight))
            }
            n => (8, u64::from(n)),
        };
        ensure!(len >= header && len <= end - at, "Invalid media box");
        if &tag == find {
            list.push(Atom {
                at,
                payload: at + header,
                end: at + len,
            });
            if list.len() == max {
                break;
            }
        }
        at += len;
    }
    Ok(list)
}
fn one(r: &mut (impl Read + Seek), parent: &Atom, tag: &[u8; 4]) -> Result<Atom> {
    children(r, parent.payload, parent.end, tag, 1)?
        .pop()
        .context("Missing media box")
}
#[derive(Debug)]
pub struct Track {
    pub offset: u64,
    pub title: String,
}
pub fn list(r: &mut (impl Read + Seek)) -> Result<Vec<Track>> {
    let size = r.seek(SeekFrom::End(0))?;
    let moov = children(r, 0, size, b"moov", 1)?
        .pop()
        .context("Missing movie box")?;
    let tracks = children(r, moov.payload, moov.end, b"trak", 33)?;
    ensure!(tracks.len() <= 32, "Too many streams");
    let mut audio = Vec::new();
    for track in tracks {
        let mdia = one(r, &track, b"mdia")?;
        let handler = one(r, &mdia, b"hdlr")?;
        ensure!(handler.end - handler.payload >= 24, "Invalid media handler");
        r.seek(SeekFrom::Start(handler.payload + 8))?;
        let mut code = [0; 4];
        r.read_exact(&mut code)?;
        if &code != b"soun" {
            continue;
        }
        let mut label = vec![0; (handler.end - handler.payload - 24).min(256) as usize];
        r.seek(SeekFrom::Start(handler.payload + 24))?;
        r.read_exact(&mut label)?;
        let name = String::from_utf8_lossy(&label)
            .chars()
            .take_while(|c| *c != '\0')
            .filter(|c| !c.is_control())
            .take(72)
            .collect::<String>();
        audio.push(Track {
            offset: track.at + 4,
            title: name.trim().to_owned(),
        });
    }
    ensure!(
        audio.len() <= 6,
        "The editor supports up to six audio tracks"
    );
    Ok(audio)
}
#[cfg(test)]
mod tests {
    #[test]
    fn refuses_oversized_and_truncated_boxes_without_loading_media() {
        use std::io::Cursor;
        for data in [
            vec![0, 0, 0, 7, b'm', b'o', b'o', b'v'],
            vec![0, 0, 0, 1, b'm', b'o', b'o', b'v', 0, 1],
            vec![255; 16],
        ] {
            assert!(super::list(&mut Cursor::new(data)).is_err());
        }
    }
}
