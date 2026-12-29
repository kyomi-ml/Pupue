//! Small, in-memory, silent previews. WIC receives packed rows only. A preview
//! never uses a shell thumbnail cache or creates a file in the user's library.
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use windows::Win32::{
    Graphics::Imaging::*,
    System::Com::{
        CoCreateInstance, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
    },
    UI::Shell::SHCreateMemStream,
};

pub(crate) fn jpeg(w: u32, h: u32, packed: &[u8]) -> Result<String> {
    ensure!(
        (1..=768).contains(&w) && (1..=432).contains(&h) && packed.len() == (w * h * 3) as usize,
        "Invalid preview data"
    );
    // SAFETY: calling thread is in COM. WIC copies the bounded BGR rows
    // before return, and the seekable memory stream owns all encoded bytes.
    let data = unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(None).context("Create preview stream")?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut output, mut options) = (None, None);
        encoder.CreateNewFrame(&mut output, &mut options)?;
        let frame = output.context("Create JPEG frame")?;
        frame.Initialize(options.as_ref())?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        ensure!(
            format == GUID_WICPixelFormat24bppBGR,
            "Unsupported preview layout"
        );
        frame.WritePixels(h, w * 3, packed)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        ensure!((1..=1_048_576).contains(&stat.cbSize), "Oversized preview");
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut data = vec![0; stat.cbSize as usize];
        let mut n = 0;
        stream
            .Read(data.as_mut_ptr().cast(), data.len() as u32, Some(&mut n))
            .ok()?;
        ensure!(n as usize == data.len(), "Incomplete preview data");
        data
    };
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(data)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn geometry_checked_before_encoding() {
        assert!(super::jpeg(768, 432, &[]).is_err());
        assert!(super::jpeg(u32::MAX, 0, &[]).is_err());
    }
}
