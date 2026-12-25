//! Makes the demo footage of the tests and the README: six illustrated landscapes with ambient sound, a music track, a
//! spoken track and two pictures. Everything is generated here, so there is no third-party material in it.
//!
//! `cargo run --release -p q-edit --example demo_footage -- <folder>` makes all files,
//! `... -- <folder> --stills [name]` one frame of every scene, to look at.
//!
//! Needs FFmpeg like the program does; the spoken track uses a Windows voice, and nothing is played.

mod draw;
mod scenes;
mod sound;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use draw::{Img, Rng};
use scenes::Scene;

const VOICE: &str = "Every journey starts with a little curiosity. We woke before sunrise and watched the mountains \
    turn gold. Later the road led us down to the sea, through quiet forests, and into a city that never seemed to \
    sleep. Pack light, stay curious, and take your time. The best views are the ones you did not plan.";

/// The bytes of a picture, with a little noise so that gradients don't show bands.
fn bytes(img: &Img, seed: u64) -> Vec<u8> {
    let mut r = Rng::new(seed);
    let mut out = Vec::with_capacity(img.px.len() * 3);
    for p in &img.px {
        let d = r.unit();
        out.extend(p.map(|v| (v + d) as u8));
    }
    out
}

fn save(img: &Img, to: &Path) -> Result<()> {
    let data = bytes(img, 0);
    Ok(image::save_buffer(to, &data, img.w as u32, img.h as u32, image::ColorType::Rgb8)?)
}

fn ffmpeg() -> Result<Command> {
    let mut c = qedit_media::tools::ffmpeg(true)?;
    c.arg("-y");
    Ok(c)
}

fn film(out: &Path, s: &dyn Scene) -> Result<()> {
    let i = s.info();
    let (wav, part) = (out.join(format!("{}.wav", i.name)), out.join(format!("{}.part.mp4", i.name)));
    sound::write(&wav, &sound::ambient(i.name, i.secs))?;
    let mut p = ffmpeg()?
        .args([
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{}x{}", i.w, i.h),
            "-r",
            &i.fps.to_string(),
        ])
        .args(["-i", "-", "-i"])
        .arg(&wav)
        .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,noise=c0s=3:c0f=t+u"])
        .args(["-c:v", "libx264", "-preset", "medium", "-crf", "16", "-maxrate", "16M", "-bufsize", "32M"])
        .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
        .args(["-c:a", "aac", "-b:a", "160k", "-shortest", "-movflags", "+faststart"])
        .arg(&part)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut to = p.stdin.take().context("no way to FFmpeg")?;
    let frames: Vec<u32> = (0..i.secs * i.fps).collect();
    // some cores stay free for the encoder and the rest of the computer
    let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).max(1));
    for some in frames.chunks(threads) {
        let made: Vec<Vec<u8>> = std::thread::scope(|scope| {
            let at = |n: u32| move || bytes(&s.frame(n as f32 / i.fps as f32), n.into());
            let all: Vec<_> = some.iter().map(|&n| scope.spawn(at(n))).collect();
            all.into_iter().map(|t| t.join().expect("a frame can be drawn")).collect()
        });
        for f in made {
            to.write_all(&f)?;
        }
    }
    drop(to);
    ensure!(p.wait()?.success(), "FFmpeg failed for {}", i.name);
    std::fs::rename(part, out.join(format!("{}.mp4", i.name)))?;
    Ok(std::fs::remove_file(wav)?)
}

/// Speaks the text into a file.
fn voice(out: &Path) -> Result<()> {
    let raw = out.join("voice_raw.wav");
    let script = "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        try { $s.SelectVoice('Microsoft Zira Desktop') } catch {}; $s.Rate = 0; \
        $s.SetOutputToWaveFile($env:DEMO_WAV); $s.Speak($env:DEMO_TEXT); $s.Dispose()";
    let spoken = Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .env("DEMO_WAV", &raw)
        .env("DEMO_TEXT", VOICE)
        .status()?;
    ensure!(spoken.success(), "Windows couldn't speak the text");
    let done = ffmpeg()?
        .arg("-i")
        .arg(&raw)
        .args(["-af", "adelay=300,apad=pad_dur=0.5,loudnorm=I=-18:TP=-2", "-ar", "48000", "-ac", "1"])
        .arg(out.join("voice_travel.wav"))
        .status()?;
    ensure!(done.success(), "FFmpeg failed for the voice");
    Ok(std::fs::remove_file(raw)?)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().context("which folder should the footage go to?")?);
    std::fs::create_dir_all(out)?;
    let stills = args.iter().any(|a| a == "--stills");
    let only = args.get(2);
    if only.is_none() {
        scenes::logo().save_png(out.join("logo.png"))?;
        save(&scenes::dunes(), &out.join("dunes.png"))?;
    }
    if !stills {
        sound::write(&out.join("music.wav"), &sound::music(30))?;
        voice(out)?;
    }
    for make in scenes::ALL {
        let s = make();
        let i = s.info();
        if only.is_some_and(|n| n != i.name) {
            continue;
        }
        if stills {
            save(&s.frame(i.secs as f32 * 0.45), &out.join(format!("still_{}.png", i.name)))?;
        } else {
            film(out, &*s)?;
        }
        println!("{}: {}", i.name, i.about);
    }
    Ok(())
}
