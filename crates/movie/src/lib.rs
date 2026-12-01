//! Pre-rendered movie container and `ffmpeg` transcoder.
//!
//! Adapted from KJK (`kjk-engine/kjk`, MIT).
//!
//! SWTOR's cutscenes are Bink (`.bik`), which OpenHero does not decode
//! directly. `ffmpeg::Ffmpeg::transcode` converts a Bink file once into a
//! simple frame-indexed file kept in the cache: JPEG frames and an MP3 (or
//! FLAC) audio track.
//!
//! Binary layout: `OHMOVIE1`, width, height, frame rate numerator and
//! denominator, frame count, sound coding (0 none, 1 MP3, 2 FLAC), sound
//! offset and length, then each frame's offset and length, followed by the
//! sound bytes and frame bytes. Counts are little-endian `u32`, and offsets
//! and lengths are little-endian `u64`.

pub mod ffmpeg;

use std::ops::Range;

const MAGIC: &[u8; 8] = b"OHMOVIE1";

/// How a movie's sound is coded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coding {
    Mp3,
    Flac,
}

impl Coding {
    fn code(coding: Option<Coding>) -> u32 {
        match coding {
            None => 0,
            Some(Coding::Mp3) => 1,
            Some(Coding::Flac) => 2,
        }
    }

    fn from_code(code: u32) -> Result<Option<Coding>, String> {
        match code {
            0 => Ok(None),
            1 => Ok(Some(Coding::Mp3)),
            2 => Ok(Some(Coding::Flac)),
            _ => Err(format!("sound coding {code}")),
        }
    }
}

/// A movie: JPEG frames at a steady rate, and an optional audio track.
pub struct Movie {
    bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Frames per second as a fraction (29.97 is 2997/100).
    pub rate: (u32, u32),
    frames: Vec<Range<usize>>,
    sound: Option<(Coding, Range<usize>)>,
}

impl Movie {
    /// Encodes `frames` (JPEGs) and optional `sound` into a `Movie` byte stream.
    pub fn encode(
        (width, height): (u32, u32),
        rate: (u32, u32),
        frames: &[&[u8]],
        sound: Option<(Coding, &[u8])>,
    ) -> Vec<u8> {
        let header = MAGIC.len() + 4 * 6 + 16 + frames.len() * 16;
        let mut out = Vec::with_capacity(
            header + frames.iter().map(|f| f.len()).sum::<usize>() + sound.map_or(0, |s| s.1.len()),
        );
        out.extend_from_slice(MAGIC);
        for value in [width, height, rate.0, rate.1, frames.len() as u32] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        let mut at = header as u64;
        out.extend_from_slice(&Coding::code(sound.map(|s| s.0)).to_le_bytes());
        let sound_len = sound.map_or(0, |s| s.1.len() as u64);
        for value in [at, sound_len] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        at += sound_len;
        for frame in frames {
            for value in [at, frame.len() as u64] {
                out.extend_from_slice(&value.to_le_bytes());
            }
            at += frame.len() as u64;
        }
        if let Some((_, sound)) = sound {
            out.extend_from_slice(sound);
        }
        for frame in frames {
            out.extend_from_slice(frame);
        }
        out
    }

    pub fn decode(bytes: Vec<u8>) -> Result<Movie, String> {
        let mut at = MAGIC.len();
        if bytes.get(..at) != Some(&MAGIC[..]) {
            return Err("not a movie".into());
        }
        let u32_at = |at: &mut usize| -> Result<u32, String> {
            let word = bytes.get(*at..*at + 4).ok_or("cut short")?;
            *at += 4;
            Ok(u32::from_le_bytes(word.try_into().expect("four bytes")))
        };
        let [width, height, num, den, count] = [(); 5].map(|_| u32_at(&mut at));
        let (width, height, rate, count) = (width?, height?, (num?, den?), count?);
        let coding = Coding::from_code(u32_at(&mut at)?)?;
        let range = |at: &mut usize| -> Result<Range<usize>, String> {
            let pair = bytes.get(*at..*at + 16).ok_or("cut short")?;
            *at += 16;
            let start = u64::from_le_bytes(pair[..8].try_into().expect("eight bytes")) as usize;
            let len = u64::from_le_bytes(pair[8..].try_into().expect("eight bytes")) as usize;
            let end = start.checked_add(len).filter(|end| *end <= bytes.len());
            end.map(|end| start..end)
                .ok_or_else(|| "a part past the end".into())
        };
        let sound_range = range(&mut at)?;
        let frames = (0..count)
            .map(|_| range(&mut at))
            .collect::<Result<Vec<_>, _>>()?;
        if rate.0 == 0 || rate.1 == 0 {
            return Err("no frame rate".into());
        }
        Ok(Movie {
            width,
            height,
            rate,
            frames,
            sound: coding.map(|coding| (coding, sound_range)),
            bytes,
        })
    }

    pub fn frames(&self) -> usize {
        self.frames.len()
    }

    /// Frame `n`'s JPEG bytes.
    pub fn frame(&self, n: usize) -> Option<&[u8]> {
        self.frames.get(n).map(|range| &self.bytes[range.clone()])
    }

    /// The frame index shown `seconds` in (clamped to the last frame).
    pub fn frame_at(&self, seconds: f64) -> usize {
        let n = (seconds.max(0.0) * f64::from(self.rate.0) / f64::from(self.rate.1)) as usize;
        n.min(self.frames.len().saturating_sub(1))
    }

    /// Total duration of the video frames in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 * f64::from(self.rate.1) / f64::from(self.rate.0)
    }

    pub fn sound(&self) -> Option<(Coding, &[u8])> {
        self.sound
            .as_ref()
            .map(|(coding, range)| (*coding, &self.bytes[range.clone()]))
    }
}

/// Decodes a JPEG frame into `(width, height, rgba_pixels)`.
pub fn picture(jpeg: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let image = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .map_err(|error| error.to_string())?
        .to_rgba8();
    Ok((image.width(), image.height(), image.into_raw()))
}

/// Splits a concatenated JPEG stream (`ffmpeg`'s `image2pipe`) into individual
/// JPEG slices, from SOI (`FF D8`) to EOI (`FF D9`).
pub fn split_jpegs(stream: &[u8]) -> Result<Vec<&[u8]>, String> {
    let mut frames = Vec::new();
    let mut at = 0;
    let byte = |at: usize| {
        stream
            .get(at)
            .copied()
            .ok_or_else(|| format!("a JPEG cut short at byte {at}"))
    };
    while at < stream.len() {
        if byte(at)? != 0xff || byte(at + 1)? != 0xd8 {
            return Err(format!("no JPEG starts at byte {at}"));
        }
        let start = at;
        at += 2;
        loop {
            if byte(at)? != 0xff {
                return Err(format!("no marker at byte {at}"));
            }
            match byte(at + 1)? {
                // Fill before a marker.
                0xff => at += 1,
                0xd9 => {
                    at += 2;
                    break;
                }
                0x01 | 0xd0..=0xd7 => at += 2,
                marker => {
                    let len = usize::from(u16::from_be_bytes([byte(at + 2)?, byte(at + 3)?]));
                    at += 2 + len;
                    if marker == 0xda {
                        loop {
                            let next = stream[at.min(stream.len())..]
                                .iter()
                                .position(|b| *b == 0xff)
                                .map(|offset| at + offset)
                                .ok_or("a JPEG's scan runs off the end")?;
                            match byte(next + 1)? {
                                0x00 | 0xd0..=0xd7 => at = next + 2,
                                _ => {
                                    at = next;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        frames.push(&stream[start..at]);
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_round_trip() {
        let f0 = [0xff, 0xd8, 0xff, 0xd9];
        let f1 = [0xff, 0xd8, 0xff, 0xe0, 0x00, 0x02, 0xff, 0xd9];
        let bytes = Movie::encode(
            (1280, 720),
            (30, 1),
            &[&f0, &f1],
            Some((Coding::Mp3, b"audio")),
        );
        let movie = Movie::decode(bytes).unwrap();
        assert_eq!((movie.width, movie.height), (1280, 720));
        assert_eq!(movie.rate, (30, 1));
        assert_eq!(movie.frames(), 2);
        assert_eq!(movie.frame(0), Some(&f0[..]));
        assert_eq!(movie.frame(1), Some(&f1[..]));
        assert_eq!(movie.sound(), Some((Coding::Mp3, &b"audio"[..])));
        assert_eq!(movie.frame_at(0.0), 0);
        assert_eq!(movie.frame_at(10.0), 1);
    }

    #[test]
    fn split_jpegs_handles_multiple_frames_and_stuffed_scan_bytes() {
        let mut stream = Vec::new();
        // Frame 1: SOI, SOS (len 2), scan with stuffed FF 00, EOI
        let frame1 = [
            0xff, 0xd8, 0xff, 0xda, 0x00, 0x02, 0x12, 0xff, 0x00, 0x34, 0xff, 0xd9,
        ];
        let frame2 = [0xff, 0xd8, 0xff, 0xd9];
        stream.extend_from_slice(&frame1);
        stream.extend_from_slice(&frame2);

        let split = split_jpegs(&stream).unwrap();
        assert_eq!(split.len(), 2);
        assert_eq!(split[0], &frame1[..]);
        assert_eq!(split[1], &frame2[..]);
    }
}
