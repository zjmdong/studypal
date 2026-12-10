//! Read only the header of the three image types accepted by the scene channel.
use base64::{engine::general_purpose::STANDARD, read::DecoderReader};
use std::io::{self, Read};

fn bytes<const N: usize>(r: &mut impl Read) -> Option<[u8; N]> {
    let mut buf = [0; N];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

pub(super) fn dimensions(url: &str) -> Option<[u32; 2]> {
    let (kind, data) = url.split_once(',')?;
    let mut r = DecoderReader::new(data.as_bytes(), &STANDARD);
    match kind {
        "data:image/png;base64" => {
            let h = bytes::<24>(&mut r)?;
            if &h[..8] != b"\x89PNG\r\n\x1a\n" || &h[12..16] != b"IHDR" {
                return None;
            }
            Some([
                u32::from_be_bytes(h[16..20].try_into().ok()?),
                u32::from_be_bytes(h[20..24].try_into().ok()?),
            ])
        }
        "data:image/webp;base64" => {
            let h = bytes::<30>(&mut r)?;
            if &h[..4] != b"RIFF" || &h[8..12] != b"WEBP" {
                return None;
            }
            let little24 = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], 0]);
            match &h[12..16] {
                b"VP8X" => Some([1 + little24(24), 1 + little24(27)]),
                b"VP8L" if h[20] == 0x2f => {
                    let size = u32::from_le_bytes(h[21..25].try_into().ok()?);
                    Some([1 + (size & 0x3fff), 1 + ((size >> 14) & 0x3fff)])
                }
                b"VP8 " if h[23..26] == [0x9d, 0x01, 0x2a] => Some([
                    (u16::from_le_bytes([h[26], h[27]]) & 0x3fff).into(),
                    (u16::from_le_bytes([h[28], h[29]]) & 0x3fff).into(),
                ]),
                _ => None,
            }
        }
        "data:image/jpeg;base64" => {
            if bytes::<2>(&mut r)? != [0xff, 0xd8] {
                return None;
            }
            loop {
                if bytes::<1>(&mut r)? != [0xff] {
                    return None;
                }
                let mut marker = bytes::<1>(&mut r)?[0];
                while marker == 0xff {
                    marker = bytes::<1>(&mut r)?[0];
                }
                if matches!(marker, 0xd9 | 0xda) {
                    return None;
                }
                let len = u16::from_be_bytes(bytes(&mut r)?).checked_sub(2)?;
                if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
                    && len >= 5
                {
                    let [_, h1, h2, w1, w2] = bytes(&mut r)?;
                    return Some([
                        u16::from_be_bytes([w1, w2]).into(),
                        u16::from_be_bytes([h1, h2]).into(),
                    ]);
                }
                if io::copy(&mut r.by_ref().take(len.into()), &mut io::sink()).ok()?
                    != u64::from(len)
                {
                    return None;
                }
            }
        }
        _ => None,
    }
}
