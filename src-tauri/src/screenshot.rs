//! Captura de um monitor para um PNG.

use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};

/// Pixels BGRA, de cima para baixo.
fn grab(x: i32, y: i32, width: i32, height: i32) -> Option<Vec<u8>> {
    let mut pixels = vec![0u8; usize::try_from(width).ok()? * usize::try_from(height).ok()? * 4];
    // SAFETY: o buffer tem largura × altura × 4 bytes, o que GetDIBits grava em 32 bits;
    // tudo que é criado aqui é liberado antes de sair.
    let ok = unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, width, height, screen, x, y, SRCCOPY | CAPTUREBLT) != 0;
        SelectObject(memory, old);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of_val(&info.bmiHeader) as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let lines = GetDIBits(memory, bitmap, 0, height as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), screen);
        copied && lines == height
    };
    ok.then_some(pixels)
}

/// Tira o que o Windows não aceita em nome de arquivo.
fn file_name(title: &str, stamp: &str) -> String {
    let clean: String = format!("{title} {stamp}")
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c })
        .collect();
    format!("{}.png", clean.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn save(folder: &Path, title: &str, stamp: &str, area: (i32, i32, i32, i32)) -> Result<PathBuf, String> {
    let (x, y, width, height) = area;
    let bgra = grab(x, y, width, height).ok_or("O Windows não deixou capturar a tela")?;
    let rgb: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let path = folder.join(file_name(title, stamp));
    let file = fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_file_names() {
        assert_eq!(file_name("Jogo: A/B?", "2026-01-01 10-00-00"), "Jogo A B 2026-01-01 10-00-00.png");
    }
}
