//! Small copies of big videos, for smooth editing. Every picture in them is a key picture, so jumping
//! around and playing backwards cost nothing; the times are exactly those of the original.
use crate::stream::look;
use crate::{Cancel, Program, Progress, ffmpeg};
use anyhow::{Context, Result, bail};
use qedit_core::{Media, MediaInfo, MediaKind, TICKS, paths};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

/// Half of Full HD, or a third of 4K: the shorter side gets 540 or 720 pixels.
pub fn proxy_size(info: &MediaInfo) -> (u32, u32) {
    let (w, h) = (info.width.max(2), info.height.max(2));
    let short = if w.min(h) > 1200 { 720.0 } else { 540.0 };
    let k = (short / w.min(h) as f64).min(1.0);
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// Makes a small copy in the cache, or finds the one that is there. Takes about as long as decoding
/// the file; call it from a background thread.
pub fn make_proxy(media: &Media, progress: &Progress, cancel: &Cancel) -> Result<PathBuf> {
    proxy_in(&paths::cache_dir().join("proxies"), media, progress, cancel)
}

fn proxy_in(dir: &Path, media: &Media, progress: &Progress, cancel: &Cancel) -> Result<PathBuf> {
    let i = &media.info;
    if media.kind != MediaKind::Video {
        bail!("Only videos have proxies");
    }
    if i.alpha {
        bail!("{} is partly transparent, which a proxy can't keep", media.name);
    }
    let mut h = DefaultHasher::new();
    (1u32, &media.path, i.bytes, i.modified).hash(&mut h);
    let file = dir.join(format!("{:016x}.mp4", h.finish()));
    if file.exists() {
        crate::cache::touch(&file);
        progress.set(1.0);
        return Ok(file);
    }
    fs::create_dir_all(dir).context("The cache folder can't be written")?;
    let part = file.with_extension("part");
    // the graphics card takes the load of decoding big videos, where it can
    let big = i.width as u64 * i.height as u64 >= 2560 * 1440;
    let mut run = copy(media, &part, big, progress, cancel);
    if big && run.is_err() && !cancel.cancelled() {
        run = copy(media, &part, false, progress, cancel);
    }
    if let Err(e) = run.and_then(|_| Ok(fs::rename(&part, &file)?)) {
        let _ = fs::remove_file(&part);
        cancel.check()?;
        log::warn!("proxy: {e:#}");
        return Err(e.context(format!("No proxy could be made of {}", media.name)));
    }
    progress.set(1.0);
    Ok(file)
}

fn copy(media: &Media, to: &Path, hw: bool, progress: &Progress, cancel: &Cancel) -> Result<()> {
    let i = &media.info;
    let mut c = ffmpeg(true)?;
    if hw {
        c.args(["-hwaccel", "d3d11va"]);
    }
    c.arg("-copyts").arg("-i").arg(&media.path).args(["-map", "0:V:0"]);
    let deinterlace = if i.interlaced { "bwdif=mode=send_frame:deint=interlaced," } else { "" };
    let (w, h) = proxy_size(i);
    let look = look(i, MediaKind::Video, w, h);
    c.args(["-vf", &format!("settb=1/{TICKS},setpts=PTS-{},{deinterlace}{look}", i.start.0)]);
    c.args(["-fps_mode", "passthrough", "-enc_time_base", "1:90000", "-video_track_timescale", "90000"]);
    c.args(
        "-c:v libx264 -preset superfast -tune fastdecode -g 1 -crf 21 -colorspace bt709 -color_trc bt709 \
         -color_primaries bt709 -color_range tv -progress pipe:1 -nostats -y -f mp4"
            .split_whitespace(),
    );
    c.arg(to);
    Program::start(c, cancel)?.lines(|l| {
        if let Some(t) = l.strip_prefix("out_time_us=").and_then(|t| t.parse::<f64>().ok()) {
            progress.set(t / 1e6 / i.dur.secs().max(0.01));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use crate::{FrameSpec, FrameStream, probe};
    use qedit_core::{Fps, MediaId, Time};

    #[test]
    fn a_proxy_shows_the_same_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.ts");
        let v = format!("{},select='mod(n,7)-3'", numbered("50", 200, 1280, 720));
        let codec = "-fps_mode passthrough -c:v libx264 -preset ultrafast -bf 2";
        ff(&format!("-f lavfi -i {} {codec} {}", q(Path::new(&v)), q(&file)));
        let (kind, info) = probe(&file).unwrap();
        assert!(info.start > Time::ZERO);
        let mut media = Media {
            id: MediaId(1),
            path: file,
            rel: None,
            name: "a.ts".into(),
            kind,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        };
        let progress = Progress::new();
        let made = proxy_in(dir.path(), &media, &progress, &Cancel::new()).unwrap();
        assert_eq!(progress.get(), 1.0);
        let (_, small) = probe(&made).unwrap();
        assert_eq!((small.width, small.height, small.start), (960, 540, Time::ZERO));
        media.proxy = Some(made);
        let show = |proxy: bool, at: f64| {
            let s = FrameSpec::of(&media, proxy, Time::from_secs(at), Fps::new(30, 1), (320, 180));
            let mut f = FrameStream::open(&s).unwrap();
            (0..40).map(|_| number(&f.next().unwrap().data, 320, 180)).collect::<Vec<_>>()
        };
        for at in [0.0, 1.71, 3.5] {
            assert_eq!(show(true, at), show(false, at), "{at}");
        }
        let stopped = Cancel::new();
        stopped.cancel();
        media.info.bytes += 1; // another file
        assert_eq!(proxy_in(dir.path(), &media, &progress, &stopped).unwrap_err().to_string(), "Cancelled");
    }
}
