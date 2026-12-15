//! Embed PC Protector icons for Explorer and the taskbar. Optionally write an installer ICO.

#[path = "../appicon.rs"]
#[allow(dead_code)]
mod appicon;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};

const RT_ICON: usize = 3;
const RT_GROUP_ICON: usize = 14;
const RT_VERSION: usize = 16;

// Each VS_VERSIONINFO child starts on a DWORD boundary. String values use
// UTF-16 code units for their length, binary values use bytes.
fn version_info() -> Vec<u8> {
    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }
    fn block(name: &str, text: bool, value: &[u8], children: Vec<Vec<u8>>) -> Vec<u8> {
        let mut bytes = vec![0, 0];
        let size = if text { value.len() / 2 } else { value.len() };
        bytes.extend((size as u16).to_le_bytes());
        bytes.extend((text as u16).to_le_bytes());
        bytes.extend(wide(name));
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend(value);
        for child in children {
            bytes.resize(bytes.len().next_multiple_of(4), 0);
            bytes.extend(child);
        }
        let length = bytes.len() as u16;
        bytes[..2].copy_from_slice(&length.to_le_bytes());
        bytes
    }
    let version = env!("CARGO_PKG_VERSION");
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u32>().unwrap();
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u32>().unwrap();
    let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u32>().unwrap();
    let ms = (major << 16) | minor;
    let ls = patch << 16;
    let fixed: Vec<u8> = [
        0xFEEF04BD, 0x10000, ms, ls, ms, ls, 0x3f, 0, 0x40004, 1, 0, 0, 0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings = [
        ("ProductName", "PC Protector"),
        ("FileDescription", "PC Protector"),
        ("OriginalFilename", "PC-Protector.exe"),
        ("InternalName", "pc-protector"),
        ("ProductVersion", version),
        ("FileVersion", version),
    ]
    .into_iter()
    .map(|(key, value)| block(key, true, &wide(value), vec![]))
    .collect();
    let table = block("040904B0", true, &[], strings);
    let language = block("Translation", false, &[0x09, 0x04, 0xb0, 0x04], vec![]);
    block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        vec![
            block("StringFileInfo", true, &[], vec![table]),
            block("VarFileInfo", true, &[], vec![language]),
        ],
    )
}

fn main() {
    let Some(target) = std::env::args().nth(1) else {
        eprintln!("Usage: embed_icon.exe PATH_TO_EXE");
        std::process::exit(2);
    };
    let path: Vec<u16> = OsStr::new(&target).encode_wide().chain(Some(0)).collect();

    let images: Vec<(u32, Vec<u8>)> = appicon::SIZES
        .iter()
        .map(|&s| {
            (
                s,
                appicon::dib(s, &appicon::render(s, appicon::Badge::None)),
            )
        })
        .collect();

    if let Some(ico) = std::env::args_os().nth(2) {
        if let Some(dir) = std::path::Path::new(&ico).parent() {
            wizard_art(dir).expect("Could not write setup images");
        }
        let mut output = vec![0, 0, 1, 0];
        output.extend_from_slice(&(images.len() as u16).to_le_bytes());
        let mut offset = (6 + images.len() * 16) as u32;
        for (size, data) in &images {
            let dim = *size as u8;
            output.extend_from_slice(&[dim, dim, 0, 0, 1, 0, 32, 0]);
            output.extend_from_slice(&(data.len() as u32).to_le_bytes());
            output.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (_, data) in &images {
            output.extend_from_slice(data);
        }
        std::fs::write(ico, output).expect("Could not save the setup icon");
    }

    // GRPICONDIR followed by 14-byte resource entries.
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (i, (size, data)) in images.iter().enumerate() {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        group.extend_from_slice(&[dim, dim, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(data.len() as u32).to_le_bytes());
        group.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }

    unsafe {
        let handle = BeginUpdateResourceW(path.as_ptr(), 0);
        if handle.is_null() {
            eprintln!(
                "Could not edit resources in {target}. {}",
                std::io::Error::last_os_error()
            );
            std::process::exit(1);
        }
        let version = version_info();
        let mut ok = UpdateResourceW(
            handle,
            RT_VERSION as *const u16,
            1 as *const u16,
            0,
            version.as_ptr().cast(),
            version.len() as u32,
        ) != 0;
        for (i, (_, data)) in images.iter().enumerate() {
            ok &= UpdateResourceW(
                handle,
                RT_ICON as *const u16,
                (i + 1) as *const u16,
                0,
                data.as_ptr().cast(),
                data.len() as u32,
            ) != 0;
        }
        ok &= UpdateResourceW(
            handle,
            RT_GROUP_ICON as *const u16,
            1 as *const u16,
            0,
            group.as_ptr().cast(),
            group.len() as u32,
        ) != 0;
        if !ok {
            let err = std::io::Error::last_os_error();
            EndUpdateResourceW(handle, 1);
            eprintln!("Could not embed icon. {err}");
            std::process::exit(1);
        }
        if EndUpdateResourceW(handle, 0) == 0 {
            eprintln!(
                "Could not save the file. {}",
                std::io::Error::last_os_error()
            );
            std::process::exit(1);
        }
    }
    println!("Embedded {} icon sizes in {target}", images.len());
}

// The installer uses the same shield as the Start menu and tray. Generate both
// raster sizes from the shared artwork to avoid checking in large BMP files.
fn wizard_art(directory: &std::path::Path) -> std::io::Result<()> {
    fn bitmap(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let length = w * h * 4;
        let mut bytes = b"BM".to_vec();
        for word in [
            54 + length,
            0,
            54,
            40,
            w,
            h,
            0x00200001,
            0,
            length,
            0,
            0,
            0,
            0,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for row in rgba.chunks_exact(w as usize * 4).rev() {
            for p in row.chunks_exact(4) {
                bytes.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        bytes
    }
    const S: u32 = 192;
    const W: u32 = 492;
    const H: u32 = 942;
    let icon = appicon::render(S, appicon::Badge::None);
    std::fs::write(directory.join("setup-small.bmp"), bitmap(S, S, &icon))?;
    let mut banner = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let u = x as f32 - W as f32 * 0.5;
            let v = y as f32 - 368.;
            let d = u.hypot(v);
            let mut glow = (-(d / 240.).powi(2)).exp();
            for r in [134., 177., 230., 294., 370.] {
                glow += (1.2 - (d - r).abs()).max(0.) * 0.24;
            }
            if (x % 36 == 30 || x % 36 == 31) && y % 36 < 2 {
                glow += 0.19;
            }
            let mut rgb = [11. + glow * 20., 16. + glow * 46., 29. + glow * 95.];
            // Two overlapping sets of fine curves echo the performance chart.
            if y > 532 {
                for j in 0..22 {
                    let k = j as f32;
                    let line = 730. + 9. * k + 84. * (u / 133. + k * 0.123).sin();
                    let a = ((2. - (y as f32 - line).abs()).clamp(0., 1.)) * (1. - k / 26.);
                    for (ch, delta) in rgb.iter_mut().zip([51. + k * 3., 110. - k * 2., 203.]) {
                        *ch += delta * a;
                    }
                }
            }
            let (ix, iy) = (u as i32 + S as i32 / 2, v as i32 + S as i32 / 2);
            if (0..S as i32).contains(&ix) && (0..S as i32).contains(&iy) {
                let idx = (iy as usize * S as usize + ix as usize) * 4;
                let alpha = icon[idx + 3] as f32 / 255.;
                for i in 0..3 {
                    rgb[i] = rgb[i] * (1. - alpha) + icon[idx + i] as f32 * alpha;
                }
            }
            banner.extend(rgb.map(|v| v.round() as u8));
            banner.push(255);
        }
    }
    std::fs::write(directory.join("setup-banner.bmp"), bitmap(W, H, &banner))
}
