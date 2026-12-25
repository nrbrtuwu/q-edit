//! Looks from .cube files, as Resolve, Premiere and Photoshop write them.
use crate::Gpu;
use crate::passes::{fill, texture_2d};
use anyhow::{Context, Result, bail, ensure};
use std::path::Path;

/// A curve for each channel, a cube of colours, or both (the curve comes first then).
#[derive(Clone, Debug, PartialEq)]
pub struct Lut {
    pub title: String,
    /// Empty without a curve.
    pub curve: Vec<[f32; 3]>,
    /// The values the curve's first and last entry stand for.
    pub curve_range: [[f32; 3]; 2],
    /// Entries along each side of the cube; 0 without one.
    pub size: usize,
    /// size³ colours, red changes fastest.
    pub cube: Vec<[f32; 3]>,
    pub cube_range: [[f32; 3]; 2],
}

impl Lut {
    pub fn load(path: &Path) -> Result<Lut> {
        let data = std::fs::read(path).context("The LUT file can't be read.")?;
        Lut::parse(&String::from_utf8_lossy(&data))
    }

    pub fn parse(text: &str) -> Result<Lut> {
        let unit = [[0.0; 3], [1.0; 3]];
        let mut lut = Lut {
            title: String::new(),
            curve: vec![],
            curve_range: unit,
            size: 0,
            cube: vec![],
            cube_range: unit,
        };
        let mut curve = 0;
        let mut colours: Vec<[f32; 3]> = vec![];
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let numbers = || line.split_whitespace().filter_map(|w| w.parse::<f32>().ok());
            if line.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) {
                let v: Vec<f32> = numbers().collect();
                ensure!(v.len() == 3 && v.iter().all(|x| x.is_finite()), "This line isn't a colour: {line}");
                colours.push([v[0], v[1], v[2]]);
                continue;
            }
            let v: Vec<f32> = numbers().collect();
            let three = |what: &str| -> Result<[f32; 3]> {
                v.get(..3)
                    .and_then(|v| v.try_into().ok())
                    .with_context(|| format!("{what} needs three numbers."))
            };
            match line.split_whitespace().next().unwrap_or_default() {
                "TITLE" => lut.title = line[5..].trim().trim_matches('"').into(),
                "LUT_1D_SIZE" => curve = v.first().copied().unwrap_or(0.0) as usize,
                "LUT_3D_SIZE" => lut.size = v.first().copied().unwrap_or(0.0) as usize,
                "DOMAIN_MIN" => {
                    (lut.curve_range[0], lut.cube_range[0]) = (three("DOMAIN_MIN")?, three("DOMAIN_MIN")?)
                }
                "DOMAIN_MAX" => {
                    (lut.curve_range[1], lut.cube_range[1]) = (three("DOMAIN_MAX")?, three("DOMAIN_MAX")?)
                }
                "LUT_1D_INPUT_RANGE" if v.len() == 2 => lut.curve_range = [[v[0]; 3], [v[1]; 3]],
                "LUT_3D_INPUT_RANGE" if v.len() == 2 => lut.cube_range = [[v[0]; 3], [v[1]; 3]],
                _ => {}
            }
        }
        if curve == 0 && lut.size == 0 {
            bail!("This isn't a .cube file: it doesn't say how large its table is.");
        }
        ensure!(curve == 0 || (2..=65536).contains(&curve), "A curve with {curve} entries can't be used.");
        ensure!(lut.size == 0 || (2..=256).contains(&lut.size), "A cube of {} can't be used.", lut.size);
        let want = curve + lut.size.pow(3);
        ensure!(colours.len() >= want, "The LUT file is incomplete: {} of {want} colours.", colours.len());
        for r in [&lut.curve_range, &lut.cube_range] {
            ensure!((0..3).all(|c| r[1][c] > r[0][c]), "The LUT file's range is empty.");
        }
        lut.cube = colours[curve..want].to_vec();
        colours.truncate(curve);
        lut.curve = colours;
        Ok(lut)
    }
}

/// A look on the graphics card: the cube, then the curve, one after another in rows.
#[derive(Clone)]
pub(crate) struct LutTexture {
    pub view: wgpu::TextureView,
    /// See `fs_lut`; the amount is missing.
    pub numbers: [[f32; 4]; 5],
}

const ROW: usize = 2048;

impl LutTexture {
    pub fn new(gpu: &Gpu, l: &Lut) -> LutTexture {
        let all = l.cube.iter().chain(&l.curve);
        let mut data: Vec<[u16; 4]> = all.map(|c| [half(c[0]), half(c[1]), half(c[2]), half(1.0)]).collect();
        data.resize(data.len().next_multiple_of(ROW), [0; 4]);
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let format = wgpu::TextureFormat::Rgba16Float;
        let t = texture_2d(&gpu.device, ROW as u32, (data.len() / ROW) as u32, format, usage);
        fill(&gpu.queue, &t, bytemuck::cast_slice(&data), ROW as u32 * 8);
        // position in the table = (value - first) * step
        let range = |r: &[[f32; 3]; 2], n: usize| {
            let step = |c: usize| n.saturating_sub(1) as f32 / (r[1][c] - r[0][c]);
            ([r[0][0], r[0][1], r[0][2], 0.0], [step(0), step(1), step(2), 0.0])
        };
        let (cube, cube_step) = range(&l.cube_range, l.size);
        let (curve, curve_step) = range(&l.curve_range, l.curve.len());
        let sizes = [l.size as f32, l.curve.len() as f32, 0.0, 0.0];
        let numbers = [sizes, cube, cube_step, curve, curve_step];
        LutTexture { view: t.create_view(&Default::default()), numbers }
    }
}

/// To a 16 bit float, rounded.
fn half(x: f32) -> u16 {
    let sign = if x < 0.0 { 0x8000 } else { 0 };
    let x = x.abs().min(65504.0);
    if x < 6.1035156e-5 {
        return sign | (x * 16777216.0).round() as u16;
    }
    let bits = x.to_bits() + 0x1000; // carries into the exponent when it has to
    sign | ((bits >> 13) - (112 << 10)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves() {
        for (x, bits) in
            [(0.0, 0), (1.0, 0x3c00), (0.5, 0x3800), (-2.0, 0xc000), (65504.0, 0x7bff), (0.33325195, 0x3555)]
        {
            assert_eq!(half(x), bits, "{x}");
        }
    }

    #[test]
    fn cube_files() {
        let l = Lut::parse(
            "# made by hand\nTITLE \"Warm\"\nLUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n\
            0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
        )
        .unwrap();
        assert_eq!((l.title.as_str(), l.size, l.cube.len(), l.cube[1]), ("Warm", 2, 8, [1.0, 0.0, 0.0]));
        let l = Lut::parse(
            "\u{feff}LUT_1D_SIZE 3\r\nLUT_1D_INPUT_RANGE 0.0 2.0\r\n0 0 0\r\n.5 .5 .5\r\n1 1 1\r\n",
        )
        .unwrap();
        assert_eq!((l.curve.len(), l.curve_range[1]), (3, [2.0; 3]));
        for bad in ["", "hello", "LUT_3D_SIZE 2\n0 0 0", "LUT_3D_SIZE 2000", "LUT_1D_SIZE 2\n0 0\n1 1 1"] {
            assert!(Lut::parse(bad).is_err(), "{bad}");
        }
    }
}
