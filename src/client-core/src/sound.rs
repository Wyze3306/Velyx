//! Short interface sounds, computed rather than shipped. The result is a whole
//! WAV file in memory, which is what Windows plays without a decoder.
use std::f32::consts::TAU;

const RATE: u32 = 44100;
const HEADER: usize = 44;

// One damped sine: hertz at the start and at the end, seconds to fall by e, level.
struct Partial(f32, f32, f32, f32);

struct Tone {
    seconds: f32,
    noise: f32,
    partials: &'static [Partial],
}

const TONES: [Tone; 4] = [
    // Soft: a muffled tap.
    Tone {
        seconds: 0.055,
        noise: 0.25,
        partials: &[Partial(240., 190., 0.012, 1.)],
    },
    // Click: the edge of a mouse button.
    Tone {
        seconds: 0.03,
        noise: 0.5,
        partials: &[Partial(1900., 1700., 0.005, 0.8)],
    },
    // Pop: a bubble.
    Tone {
        seconds: 0.075,
        noise: 0.,
        partials: &[Partial(320., 760., 0.02, 1.)],
    },
    // Chime: two notes ringing together, for what is worth looking at.
    Tone {
        seconds: 0.42,
        noise: 0.,
        partials: &[
            Partial(880., 880., 0.09, 0.7),
            Partial(1318.5, 1318.5, 0.12, 0.5),
        ],
    },
];

fn samples(tone: &Tone, volume: f32) -> Vec<i16> {
    let count = (tone.seconds * RATE as f32) as usize;
    let mut phases = vec![0f32; tone.partials.len()];
    // A fixed seed: the same sound every time, with no pitch or level drift.
    let mut seed = 0x2545_f491_u32;
    let mut smooth = 0f32;
    let mut wave: Vec<f32> = (0..count)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let progress = i as f32 / count as f32;
            let mut value = 0.;
            for (phase, Partial(from, to, decay, level)) in phases.iter_mut().zip(tone.partials) {
                *phase = (*phase + TAU * (from + (to - from) * progress) / RATE as f32) % TAU;
                value += phase.sin() * level * (-t / decay).exp();
            }
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            smooth += (seed as f32 / u32::MAX as f32 * 2. - 1. - smooth) * 0.35;
            value += smooth * tone.noise * (-t / 0.004).exp();
            // Starting or stopping away from zero is a crackle of its own.
            let edge = (t / 0.001).min((1. - progress) / 0.15).min(1.);
            value * edge
        })
        .collect();
    let peak = wave.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-6);
    // The ear hears loudness roughly as a power of the level.
    let level = volume.clamp(0., 1.).powi(2) * 0.8 / peak;
    wave.iter_mut()
        .map(|v| (*v * level * f32::from(i16::MAX)) as i16)
        .collect()
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let size = (samples.len() * 2) as u32;
    let mut file = Vec::with_capacity(HEADER + samples.len() * 2);
    file.extend(b"RIFF");
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    for field in [1u16, 1] {
        file.extend(field.to_le_bytes());
    }
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    for field in [2u16, 16] {
        file.extend(field.to_le_bytes());
    }
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    file
}

/// # Safety
/// Output points to capacity writable bytes, or is null to ask for the size.
/// Returns the size of the file, or zero when there is nothing to play.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_sound_wave(
    tone: u8,
    volume: f32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(tone) = TONES.get(usize::from(tone)) else {
        return 0;
    };
    if !volume.is_finite() || volume <= 0. {
        return 0;
    }
    let size = HEADER + (tone.seconds * RATE as f32) as usize * 2;
    if out.is_null() {
        return size;
    }
    let file = wav(&samples(tone, volume));
    if file.len() > capacity {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(file.as_ptr(), out, file.len()) };
    file.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_short_start_and_end_in_silence_and_never_clip() {
        for (i, tone) in TONES.iter().enumerate() {
            let full = samples(tone, 1.);
            let peak = full.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!((25000..=26300).contains(&peak), "{i}: {peak}");
            assert!(full.len() < RATE as usize / 2);
            assert!(full[0].unsigned_abs() < 400, "{i}: {}", full[0]);
            assert!(full.last().unwrap().unsigned_abs() < 40);
            let half = samples(tone, 0.5);
            let quieter = half.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!((quieter as f32 / peak as f32 - 0.25).abs() < 0.01);
            assert_eq!(samples(tone, 1.), full);
            assert_eq!(samples(tone, 9.), full);
        }
    }

    #[test]
    fn the_file_describes_itself_and_fits_the_size_announced() {
        for tone in 0..TONES.len() as u8 {
            let size = unsafe { velyx_sound_wave(tone, 0.5, std::ptr::null_mut(), 0) };
            let mut file = vec![0; size];
            assert_eq!(
                unsafe { velyx_sound_wave(tone, 0.5, file.as_mut_ptr(), size) },
                size
            );
            assert_eq!((&file[..4], &file[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
            let field = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
            assert_eq!(field(4) as usize, size - 8);
            assert_eq!(field(40) as usize, size - HEADER);
            assert_eq!(field(28), RATE * 2);
            assert_eq!(
                unsafe { velyx_sound_wave(tone, 0.5, file.as_mut_ptr(), size - 1) },
                0
            );
        }
        for (tone, volume) in [(9, 1.), (0, 0.), (0, f32::NAN)] {
            assert_eq!(
                unsafe { velyx_sound_wave(tone, volume, std::ptr::null_mut(), 0) },
                0
            );
        }
    }
}
