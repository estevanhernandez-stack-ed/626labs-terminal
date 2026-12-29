//! The picture pack: pictures that the person put in a folder for the Stage.
//!
//! The folder is `pictures` beside `broadcast.json`
//! (`%USERPROFILE%\.626labs\terminal\pictures\`). A picture is a PNG, JPEG
//! or WebP file. Its name is the file's name with no ending, in small
//! letters, digits and hyphens: `eggs.png` is `eggs`. The Terminal never
//! writes in the folder.
//!
//! On air, a line `[picture: eggs]` in a Host tab's message shows that
//! picture on the Stage, and a picture with the name of a host or of a role
//! is that speaker's face (`ui/stage.js`). A tab shows no picture that a
//! program wrote while the mode is on, because a mask cannot judge pixels
//! (`pictures.rs`). The pack is the other case: the person looked at each
//! picture and put it there. An agent's text can only choose a name of the
//! pack. It gives no path and no bytes.
//!
//! The checks, in order. The name's letters come first. Then the folder's
//! own list: a path is never built from a name, so the file that opens is
//! an entry that the list gave, and no name leads out of the folder. The
//! folder and the file must be real ones, not a link or a junction. Then
//! the bytes: at most 4 MB, the type by its first bytes and not by the
//! file's ending, no animation, and at most 4096 pixels a side. Nothing is
//! decoded here: the sizes are read from the picture's own head.

use std::io::Read;
use std::path::{Path, PathBuf};

/// The folder's name, beside `broadcast.json`.
pub const FOLDER: &str = "pictures";
/// The largest file.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// The most pixels on one side.
pub const MAX_SIDE: u32 = 4096;
/// The most pictures in the pack. More are left out, last in order first.
pub const MAX_PICTURES: usize = 64;
/// The longest name.
pub const MAX_NAME: usize = 32;
/// The most entries of the folder that are looked at.
const MAX_ENTRIES: usize = 512;
const ENDINGS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// The types that the Stage draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Webp,
}

/// True for a name of the pack: small letters, digits and hyphens, with no
/// hyphen first or last. So a name holds no dot and no path mark.
pub fn name_ok(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

pub fn folder_in(profile: &Path) -> PathBuf {
    super::file::path_in(profile).with_file_name(FOLDER)
}

/// The pack's files: each name with the path that the folder's list gave.
/// Of two files with one name, the first in the order of their paths counts.
fn entries(profile: &Path) -> Vec<(String, PathBuf)> {
    let folder = folder_in(profile);
    // A real folder: `symlink_metadata` says no for a link and a junction.
    if !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
        return Vec::new();
    }
    let Ok(list) = std::fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = list
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file = entry.file_name();
            let (stem, ending) = file.to_str()?.rsplit_once('.')?;
            let name = stem.to_ascii_lowercase();
            let known = ENDINGS.contains(&ending.to_ascii_lowercase().as_str());
            // An entry's own data: a link is not followed.
            let real = entry
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES);
            (known && real && name_ok(&name)).then(|| (name, entry.path()))
        })
        .collect();
    found.sort();
    found.dedup_by(|later, first| later.0 == first.0);
    found.truncate(MAX_PICTURES);
    found
}

/// The names of the pack, for the page: no path, no size, no bytes.
pub fn list(profile: &Path) -> Vec<String> {
    entries(profile).into_iter().map(|(name, _)| name).collect()
}

/// The bytes of the pack's picture `name`, checked. `None` for any refusal.
pub fn read(profile: &Path, name: &str) -> Option<Vec<u8>> {
    if !name_ok(name) {
        return None;
    }
    let (_, path) = entries(profile)
        .into_iter()
        .find(|(have, _)| have == name)?;
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    checked(&bytes).map(|_| bytes)
}

/// The type and the size of a still picture, or `None`: another type, an
/// animation, a side over the limit, or bytes that do not hold together.
pub fn checked(bytes: &[u8]) -> Option<(Kind, u32, u32)> {
    let (kind, w, h) = png(bytes).or_else(|| jpeg(bytes)).or_else(|| webp(bytes))?;
    ((1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h)).then_some((kind, w, h))
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    be16(b, at).map(u16::swap_bytes)
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    be32(b, at).map(u32::swap_bytes)
}

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// PNG: the size is in the first chunk. Then every chunk to the end mark:
/// a length, a type, the data and a check sum. A chunk of an animation
/// (APNG) refuses the file, and so does a file with no end mark.
fn png(b: &[u8]) -> Option<(Kind, u32, u32)> {
    if !b.starts_with(&PNG) || be32(b, 8)? != 13 || b.get(12..16)? != b"IHDR" {
        return None;
    }
    let (w, h) = (be32(b, 16)?, be32(b, 20)?);
    let mut at = PNG.len();
    loop {
        let len = usize::try_from(be32(b, at)?).ok()?;
        let kind = b.get(at.checked_add(4)?..at.checked_add(8)?)?;
        if kind == b"acTL" || kind == b"fcTL" || kind == b"fdAT" {
            return None;
        }
        let end = kind == b"IEND";
        at = at.checked_add(12)?.checked_add(len)?;
        if at > b.len() {
            return None;
        }
        if end {
            return Some((Kind::Png, w, h));
        }
    }
}

/// JPEG: the marks in order, up to the one that holds the size (a start of
/// frame). The picture's data or the end before a size refuses the file.
fn jpeg(b: &[u8]) -> Option<(Kind, u32, u32)> {
    if !b.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    let mut at = 2usize;
    loop {
        // A mark is FF and a code. More FF bytes can come before the code.
        if *b.get(at)? != 0xff {
            return None;
        }
        at = at.checked_add(1)?;
        let mut code = *b.get(at)?;
        while code == 0xff {
            at = at.checked_add(1)?;
            code = *b.get(at)?;
        }
        at = at.checked_add(1)?;
        match code {
            // A start of frame: a length, the depth, the height, the width.
            // C4, C8 and CC are in its range and are other things.
            0xc0..=0xcf if !matches!(code, 0xc4 | 0xc8 | 0xcc) => {
                let h = be16(b, at.checked_add(3)?)?;
                let w = be16(b, at.checked_add(5)?)?;
                return Some((Kind::Jpeg, u32::from(w), u32::from(h)));
            }
            0xda | 0xd9 => return None,
            // Marks with no length.
            0x01 | 0xd0..=0xd8 => {}
            // A length counts its own two bytes. One under 2 leaves a byte
            // of the length where the next mark must be, and that refuses
            // the file.
            _ => at = at.checked_add(usize::from(be16(b, at)?))?,
        }
    }
}

/// WebP: one RIFF block. No chunk of an animation in any place, and no
/// animation flag. The size is in the first chunk, in one of three forms.
fn webp(b: &[u8]) -> Option<(Kind, u32, u32)> {
    if b.get(0..4)? != b"RIFF" || b.get(8..12)? != b"WEBP" {
        return None;
    }
    let mut at = 12usize;
    while at < b.len() {
        let kind = b.get(at..at.checked_add(4)?)?;
        if kind == b"ANIM" || kind == b"ANMF" {
            return None;
        }
        let len = usize::try_from(le32(b, at.checked_add(4)?)?).ok()?;
        // The data, and one byte more after an odd length.
        at = at.checked_add(8)?.checked_add(len)?;
        if at > b.len() {
            return None;
        }
        at = at.checked_add(len & 1)?;
    }
    let (w, h) = match b.get(12..16)? {
        b"VP8X" => {
            if *b.get(20)? & 0x02 != 0 {
                return None;
            }
            let side = |at: usize| Some(u32::from(le16(b, at)?) | u32::from(*b.get(at + 2)?) << 16);
            (side(24)?.checked_add(1)?, side(27)?.checked_add(1)?)
        }
        b"VP8 " => {
            if b.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            (
                u32::from(le16(b, 26)? & 0x3fff),
                u32::from(le16(b, 28)? & 0x3fff),
            )
        }
        b"VP8L" => {
            if *b.get(20)? != 0x2f {
                return None;
            }
            let bits = le32(b, 21)?;
            ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
        }
        _ => return None,
    };
    Some((Kind::Webp, w, h))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0; 4]);
        out
    }

    /// A PNG's head and chunks, with no picture data that decodes: the
    /// checks here read the head only.
    pub(crate) fn png_of(w: u32, h: u32, more: &[&[u8; 4]]) -> Vec<u8> {
        let mut head = w.to_be_bytes().to_vec();
        head.extend_from_slice(&h.to_be_bytes());
        head.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut out = PNG.to_vec();
        out.extend(chunk(b"IHDR", &head));
        for kind in more {
            out.extend(chunk(kind, &[1, 2, 3]));
        }
        out.extend(chunk(b"IDAT", &[0; 9]));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    fn jpeg_of(w: u16, h: u16, frame: u8) -> Vec<u8> {
        let mut out = vec![0xff, 0xd8];
        // An application block, a fill byte, then the frame.
        out.extend_from_slice(&[0xff, 0xe0, 0, 6, b'J', b'F', b'I', b'F']);
        out.extend_from_slice(&[0xff, 0xff, frame, 0, 11, 8]);
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&[1, 1, 0x11, 0, 0xff, 0xda, 0, 2, 0xff, 0xd9]);
        out
    }

    fn riff(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        for (kind, data) in chunks {
            body.extend_from_slice(*kind);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
            if data.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    fn webp_wide(w: u32, h: u32, flags: u8) -> Vec<u8> {
        let mut data = vec![flags, 0, 0, 0];
        data.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
        data.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
        data
    }

    fn webp_lossy(w: u16, h: u16) -> Vec<u8> {
        let mut data = vec![0, 0, 0, 0x9d, 0x01, 0x2a];
        data.extend_from_slice(&w.to_le_bytes());
        data.extend_from_slice(&h.to_le_bytes());
        data
    }

    fn webp_lossless(w: u32, h: u32) -> Vec<u8> {
        let mut data = vec![0x2f];
        data.extend_from_slice(&((w - 1) | (h - 1) << 14).to_le_bytes());
        data
    }

    #[test]
    fn a_name_of_the_pack_is_small_letters_digits_and_hyphens() {
        for good in ["a", "eggs", "howie", "r2-d2", "big-win-2", &"a".repeat(32)] {
            assert!(name_ok(good), "{good}");
        }
        for bad in [
            "",
            "Eggs",
            "my pic",
            "-eggs",
            "eggs-",
            "eggs.png",
            "..",
            "a/b",
            "a\\b",
            "c:eggs",
            "eggs\n",
            "\u{e9}ggs",
            &"a".repeat(33),
        ] {
            assert!(!name_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_picture_is_a_still_png_jpeg_or_webp_of_a_fair_size() {
        assert_eq!(checked(&png_of(640, 360, &[])), Some((Kind::Png, 640, 360)));
        assert_eq!(
            checked(&png_of(4096, 4096, &[b"tEXt"])),
            Some((Kind::Png, 4096, 4096))
        );
        for frame in [0xc0, 0xc1, 0xc2] {
            assert_eq!(
                checked(&jpeg_of(800, 600, frame)),
                Some((Kind::Jpeg, 800, 600)),
                "{frame:x}"
            );
        }
        assert_eq!(
            checked(&riff(&[
                (b"VP8X", webp_wide(1280, 720, 0x10)),
                (b"VP8 ", vec![0; 5])
            ])),
            Some((Kind::Webp, 1280, 720))
        );
        assert_eq!(
            checked(&riff(&[(b"VP8 ", webp_lossy(320, 200))])),
            Some((Kind::Webp, 320, 200))
        );
        assert_eq!(
            checked(&riff(&[(b"VP8L", webp_lossless(4096, 1))])),
            Some((Kind::Webp, 4096, 1))
        );

        // An animation, in each type that can hold one.
        for kind in [b"acTL", b"fcTL", b"fdAT"] {
            assert_eq!(checked(&png_of(64, 64, &[kind])), None);
        }
        assert_eq!(
            checked(&riff(&[
                (b"VP8X", webp_wide(64, 64, 0x02)),
                (b"VP8 ", vec![0; 4])
            ])),
            None
        );
        for kind in [b"ANIM", b"ANMF"] {
            assert_eq!(
                checked(&riff(&[
                    (b"VP8X", webp_wide(64, 64, 0)),
                    (kind, vec![0; 6])
                ])),
                None
            );
        }
        // Too large, or no size.
        assert_eq!(checked(&png_of(4097, 64, &[])), None);
        assert_eq!(checked(&png_of(64, 4097, &[])), None);
        assert_eq!(checked(&png_of(0, 64, &[])), None);
        assert_eq!(checked(&jpeg_of(5000, 600, 0xc0)), None);
        assert_eq!(checked(&jpeg_of(600, 0, 0xc0)), None);
        assert_eq!(checked(&riff(&[(b"VP8X", webp_wide(4097, 64, 0))])), None);
        assert_eq!(checked(&riff(&[(b"VP8 ", webp_lossy(0, 64))])), None);
        // Other types, by their first bytes.
        for other in [
            &b"GIF89a\x01\x00\x01\x00"[..],
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            b"BM\x00\x00\x00\x00",
            b"\x00\x00\x00\x1cftypavif",
            b"",
            b"\x89PNG",
        ] {
            assert_eq!(checked(other), None, "{other:?}");
        }
        // Bytes that do not hold together.
        let whole = png_of(64, 64, &[]);
        assert_eq!(checked(&whole[..whole.len() - 12]), None, "no end mark");
        assert_eq!(checked(&whole[..40]), None, "cut in a chunk");
        let mut long = whole.clone();
        long[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(checked(&long), None, "a chunk longer than the file");
        let jpeg = jpeg_of(64, 64, 0xc0);
        assert_eq!(checked(&jpeg[..14]), None, "cut before the size");
        // The data of the picture before any size.
        assert_eq!(checked(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);
        // C4 is a table, not a size: it is passed by its length.
        let mut table = vec![0xff, 0xd8, 0xff, 0xc4, 0, 4, 9, 9];
        table.extend_from_slice(&jpeg_of(48, 32, 0xc0)[2..]);
        assert_eq!(checked(&table), Some((Kind::Jpeg, 48, 32)));
        let mut short = riff(&[(b"VP8 ", webp_lossy(64, 64))]);
        short[16..20].copy_from_slice(&900u32.to_le_bytes());
        assert_eq!(checked(&short), None, "a chunk longer than the file");
        // No start code, or no lossless mark.
        assert_eq!(checked(&riff(&[(b"VP8 ", vec![0; 10])])), None);
        assert_eq!(checked(&riff(&[(b"VP8L", vec![0; 5])])), None);
        assert_eq!(checked(&riff(&[(b"ALPH", vec![0; 10])])), None);
        assert_eq!((MAX_BYTES, MAX_SIDE), (4 * 1024 * 1024, 4096));
        // The size is the first chunk's, and the first chunk is the head.
        let mut other = png_of(64, 64, &[]);
        other[12..16].copy_from_slice(b"tEXt");
        assert_eq!(checked(&other), None, "the first chunk is not the head");
        // A mark's length of 0 or 1, before a good frame.
        for len in [0u8, 1] {
            let mut bad = vec![0xff, 0xd8, 0xff, 0xe0, 0, len];
            bad.extend_from_slice(&jpeg_of(64, 64, 0xc0)[2..]);
            assert_eq!(checked(&bad), None, "a length of {len}");
        }
        // A lossy chunk with a size and no start code.
        let mut code = riff(&[(b"VP8 ", webp_lossy(64, 64))]);
        code[23] = 0;
        assert_eq!(checked(&code), None, "no start code");
        // A RIFF file of another kind, with a chunk that looks right.
        let mut sound = riff(&[(b"VP8L", webp_lossless(64, 64))]);
        assert_eq!(checked(&sound), Some((Kind::Webp, 64, 64)));
        sound[8..12].copy_from_slice(b"WAVE");
        assert_eq!(checked(&sound), None, "not a WebP file");
    }

    /// Three pictures of 8 by 6 pixels from a real encoder (a browser's
    /// canvas). The JPEG and the WebP hold a colour profile, and the WebP
    /// holds an alpha chunk before its picture.
    #[test]
    fn a_real_encoder_s_pictures_pass() {
        let png = include_bytes!("pack_real/small.png");
        let jpeg = include_bytes!("pack_real/small.jpg");
        let webp = include_bytes!("pack_real/small.webp");
        assert_eq!(checked(png), Some((Kind::Png, 8, 6)));
        assert_eq!(checked(jpeg), Some((Kind::Jpeg, 8, 6)));
        assert_eq!(checked(webp), Some((Kind::Webp, 8, 6)));
        // The same files with the last byte cut off.
        assert_eq!(checked(&png[..png.len() - 1]), None);
        assert_eq!(checked(&webp[..webp.len() - 1]), None);
    }

    fn pack_in(tag: &str) -> (PathBuf, PathBuf) {
        let profile = std::env::temp_dir().join(format!("626-pack-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        let folder = folder_in(&profile);
        std::fs::create_dir_all(&folder).unwrap();
        (profile, folder)
    }

    #[test]
    fn the_pack_is_the_pictures_of_one_real_folder() {
        let (profile, folder) = pack_in("list");
        assert!(folder.ends_with(Path::new(".626labs").join("terminal").join("pictures")));
        let eggs = png_of(640, 360, &[]);
        let face = jpeg_of(96, 96, 0xc0);
        std::fs::write(folder.join("eggs.png"), &eggs).unwrap();
        std::fs::write(folder.join("Howie.JPG"), &face).unwrap();
        std::fs::write(
            folder.join("big-win.webp"),
            riff(&[(b"VP8 ", webp_lossy(64, 64))]),
        )
        .unwrap();
        // Not of the pack: the name, the ending, a folder, a file too large.
        std::fs::write(folder.join("my pic.png"), &eggs).unwrap();
        std::fs::write(folder.join("a.b.png"), &eggs).unwrap();
        std::fs::write(folder.join("note.txt"), b"eggs").unwrap();
        std::fs::write(folder.join("eggs"), &eggs).unwrap();
        std::fs::write(folder.join("clip.gif"), b"GIF89a").unwrap();
        std::fs::create_dir(folder.join("dir.png")).unwrap();
        std::fs::write(folder.join("huge.png"), vec![0u8; MAX_BYTES as usize + 1]).unwrap();
        // In the list by their names, and refused when they are read.
        std::fs::write(folder.join("moving.png"), png_of(64, 64, &[b"acTL"])).unwrap();
        std::fs::write(folder.join("wide.png"), png_of(5000, 64, &[])).unwrap();
        std::fs::write(folder.join("fake.png"), b"GIF89a").unwrap();
        // A picture beside the folder is not of the pack.
        std::fs::write(folder.with_file_name("secret.png"), &eggs).unwrap();

        assert_eq!(
            list(&profile),
            ["big-win", "eggs", "fake", "howie", "moving", "wide"]
        );
        assert_eq!(read(&profile, "eggs"), Some(eggs.clone()));
        assert_eq!(read(&profile, "howie"), Some(face));
        assert!(read(&profile, "big-win").is_some());
        for refused in [
            "moving",
            "wide",
            "fake",
            "huge",
            "nope",
            "secret",
            "Eggs",
            "eggs.png",
            "../secret",
            "..",
            "",
            "dir",
            "note",
        ] {
            assert_eq!(read(&profile, refused), None, "{refused:?}");
        }
        // One name twice: the first file in the order of the paths.
        std::fs::write(folder.join("eggs.jpg"), jpeg_of(32, 32, 0xc0)).unwrap();
        assert_eq!(list(&profile).iter().filter(|n| *n == "eggs").count(), 1);
        assert_eq!(read(&profile, "eggs"), Some(jpeg_of(32, 32, 0xc0)));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn the_pack_has_a_limit_and_no_folder_is_no_pack() {
        let (profile, folder) = pack_in("limit");
        for i in 0..MAX_PICTURES + 6 {
            std::fs::write(folder.join(format!("p{i:03}.png")), png_of(8, 8, &[])).unwrap();
        }
        let names = list(&profile);
        assert_eq!(names.len(), MAX_PICTURES);
        assert_eq!(names[0], "p000");
        assert_eq!(read(&profile, "p069"), None);
        assert!(read(&profile, "p063").is_some());
        // A file in the folder's place, then nothing there.
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(&folder, b"not a folder").unwrap();
        assert!(list(&profile).is_empty());
        assert_eq!(read(&profile, "p000"), None);
        std::fs::remove_file(&folder).unwrap();
        assert!(list(&profile).is_empty());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_of_the_pack() {
        use std::os::unix::fs::symlink;
        let (profile, folder) = pack_in("link");
        let outside = profile.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("out.png"), png_of(8, 8, &[])).unwrap();
        // A link to a file outside the folder.
        symlink(outside.join("out.png"), folder.join("out.png")).unwrap();
        std::fs::write(folder.join("in.png"), png_of(8, 8, &[])).unwrap();
        assert_eq!(list(&profile), ["in"]);
        assert_eq!(read(&profile, "out"), None);
        // The folder itself as a link.
        std::fs::remove_dir_all(&folder).unwrap();
        symlink(&outside, &folder).unwrap();
        assert!(list(&profile).is_empty());
        assert_eq!(read(&profile, "out"), None);
        let _ = std::fs::remove_dir_all(&profile);
    }
}
