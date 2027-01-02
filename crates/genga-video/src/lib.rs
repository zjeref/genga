//! # genga-video
//!
//! Pictures and sound in, films out.
//!
//! * [`VideoWriter`]: MP4 (H.264 + AAC), WebM, GIF, WebP, APNG; on the graphics card when possible
//! * [`Audio`], [`mix`]: load sound files, mix the strips of a document
//! * [`Overlay`]: subtitles, titles, pictures and screen effects over rendered frames

mod bitstream;
mod color;
mod encoders;
mod gif;
mod movie;
mod music;
mod mp4;
mod nvdec;
mod nvenc;
mod softdec;
mod sound_out;
mod webm;
mod writer;

mod analysis;
mod audio;
mod dsp;
mod loudness;
mod mix;
mod overlay;
mod strips;
mod synth;
pub mod subtitles;

pub use analysis::{Analysis, Band, analyze, levels};
pub use audio::Audio;
pub use encoders::ffmpeg_program;
pub use loudness::{limit, loudness, true_peak};
pub use mix::{load, mix, mix_with};
pub use movie::{Movie, MovieInfo};
pub use nvenc::GAVE_UP;
pub use music::{MOODS, Mood, Music, MusicOptions, mood, music};
pub use overlay::{Overlay, cut, fade, is_on, paint};
pub use synth::{SOUNDS, SoundKind, make as make_sound, sound_kind};
pub use strips::{MAX_DEPTH, Shots, shot_frame, strips_at};
pub use writer::{Codec, VideoOptions, VideoWriter};
use writer::{Encoder, Packet};
