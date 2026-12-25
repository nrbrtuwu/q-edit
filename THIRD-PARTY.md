# Third-party software in q-edit

This file is written by `tools/third_party.ps1`; run it after changing dependencies.

## Programs and files that come with q-edit

| What | Licence | Source |
|---|---|---|
| FFmpeg 8.1 (ffmpeg, ffprobe and their libraries), run as separate programs | GPL 3.0 or later | [FFmpeg](https://ffmpeg.org/download.html), built by [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (build scripts and library sources) |
| whisper.cpp b5454 (speech recognition) | MIT | [ggml-org/whisper.cpp](https://github.com/ggml-org/whisper.cpp) |
| ggml-vulkan.dll from llama.cpp b11446 (x64 only) | MIT | [ggml-org/llama.cpp](https://github.com/ggml-org/llama.cpp) |
| Microsoft Visual C++ runtime DLLs next to whisper.cpp | Microsoft redistributable | [Visual C++](https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files) |
| libomp140.aarch64.dll (ARM64 only) | Apache 2.0 with LLVM exception | [LLVM](https://llvm.org) |
| Montserrat SemiBold (caption font) | SIL Open Font Licence 1.1 | [JulietaUla/Montserrat](https://github.com/JulietaUla/Montserrat) |

The speech models are not part of q-edit: they are downloaded from
[ggerganov/whisper.cpp on Hugging Face](https://huggingface.co/ggerganov/whisper.cpp) (MIT) when captions are first used.

## Rust crates

The licence texts are installed with q-edit in `licenses\Rust-crates.txt`.

| Crate | Version | Licence |
|---|---|---|
| [accesskit](https://crates.io/crates/accesskit) | 0.25.2 | MIT OR Apache-2.0 |
| [accesskit_consumer](https://crates.io/crates/accesskit_consumer) | 0.39.3 | MIT OR Apache-2.0 |
| [accesskit_windows](https://crates.io/crates/accesskit_windows) | 0.35.3 | MIT OR Apache-2.0 |
| [accesskit_winit](https://crates.io/crates/accesskit_winit) | 0.34.3 | Apache-2.0 |
| [adler2](https://crates.io/crates/adler2) | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| [ahash](https://crates.io/crates/ahash) | 0.8.17 | MIT OR Apache-2.0 |
| [allocator-api2](https://crates.io/crates/allocator-api2) | 0.2.22 | MIT OR Apache-2.0 |
| [anyhow](https://crates.io/crates/anyhow) | 1.0.105 | MIT OR Apache-2.0 |
| [arboard](https://crates.io/crates/arboard) | 3.7.0 | MIT OR Apache-2.0 |
| [arrayref](https://crates.io/crates/arrayref) | 0.3.9 | BSD-2-Clause |
| [arrayvec](https://crates.io/crates/arrayvec) | 0.7.9 | MIT OR Apache-2.0 |
| [ash](https://crates.io/crates/ash) | 0.38.0+1.3.281 | MIT OR Apache-2.0 |
| [bit-set](https://crates.io/crates/bit-set) | 0.10.0 | Apache-2.0 OR MIT |
| [bit-vec](https://crates.io/crates/bit-vec) | 0.9.1 | Apache-2.0 OR MIT |
| [bitflags](https://crates.io/crates/bitflags) | 2.13.2 | MIT OR Apache-2.0 |
| [bytemuck](https://crates.io/crates/bytemuck) | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| [bytemuck_derive](https://crates.io/crates/bytemuck_derive) | 1.12.1 | Zlib OR Apache-2.0 OR MIT |
| [byteorder-lite](https://crates.io/crates/byteorder-lite) | 0.1.0 | Unlicense OR MIT |
| [cfg-if](https://crates.io/crates/cfg-if) | 1.0.5 | MIT OR Apache-2.0 |
| [clipboard-win](https://crates.io/crates/clipboard-win) | 5.4.1 | BSL-1.0 |
| [codespan-reporting](https://crates.io/crates/codespan-reporting) | 0.13.1 | Apache-2.0 |
| [color](https://crates.io/crates/color) | 0.3.3 | Apache-2.0 OR MIT |
| [colored](https://crates.io/crates/colored) | 2.2.0 | MPL-2.0 |
| [core_maths](https://crates.io/crates/core_maths) | 0.1.1 | MIT |
| [cpal](https://crates.io/crates/cpal) | 0.18.2 | Apache-2.0 |
| [crc32fast](https://crates.io/crates/crc32fast) | 1.5.6 | MIT OR Apache-2.0 |
| [crossbeam-channel](https://crates.io/crates/crossbeam-channel) | 0.5.17 | MIT OR Apache-2.0 |
| [crossbeam-deque](https://crates.io/crates/crossbeam-deque) | 0.8.8 | MIT OR Apache-2.0 |
| [crossbeam-epoch](https://crates.io/crates/crossbeam-epoch) | 0.9.21 | MIT OR Apache-2.0 |
| [crossbeam-utils](https://crates.io/crates/crossbeam-utils) | 0.8.23 | MIT OR Apache-2.0 |
| [cursor-icon](https://crates.io/crates/cursor-icon) | 1.2.0 | MIT OR Apache-2.0 OR Zlib |
| [dasp_sample](https://crates.io/crates/dasp_sample) | 0.11.0 | MIT OR Apache-2.0 |
| [data-url](https://crates.io/crates/data-url) | 0.3.2 | MIT OR Apache-2.0 |
| [dify](https://crates.io/crates/dify) | 0.8.0 | MIT |
| [document-features](https://crates.io/crates/document-features) | 0.2.12 | MIT OR Apache-2.0 |
| [dpi](https://crates.io/crates/dpi) | 0.1.2 | Apache-2.0 AND MIT |
| [ecolor](https://crates.io/crates/ecolor) | 0.38.1 | MIT OR Apache-2.0 |
| [eframe](https://crates.io/crates/eframe) | 0.38.1 | MIT OR Apache-2.0 |
| [egui](https://crates.io/crates/egui) | 0.38.1 | MIT OR Apache-2.0 |
| [egui-wgpu](https://crates.io/crates/egui-wgpu) | 0.38.1 | MIT OR Apache-2.0 |
| [egui-winit](https://crates.io/crates/egui-winit) | 0.38.1 | MIT OR Apache-2.0 |
| [egui_kittest](https://crates.io/crates/egui_kittest) | 0.38.1 | MIT OR Apache-2.0 |
| [egui_tiles](https://crates.io/crates/egui_tiles) | 0.19.0 | MIT OR Apache-2.0 |
| [either](https://crates.io/crates/either) | 1.19.0 | MIT OR Apache-2.0 |
| [emath](https://crates.io/crates/emath) | 0.38.1 | MIT OR Apache-2.0 |
| [enumn](https://crates.io/crates/enumn) | 0.1.14 | MIT OR Apache-2.0 |
| [epaint](https://crates.io/crates/epaint) | 0.38.1 | MIT OR Apache-2.0 |
| [equivalent](https://crates.io/crates/equivalent) | 1.0.3 | Apache-2.0 OR MIT |
| [error-code](https://crates.io/crates/error-code) | 3.4.0 | BSL-1.0 |
| [euclid](https://crates.io/crates/euclid) | 0.22.14 | MIT OR Apache-2.0 |
| [fastrand](https://crates.io/crates/fastrand) | 2.5.0 | Apache-2.0 OR MIT |
| [fax](https://crates.io/crates/fax) | 0.2.7 | MIT |
| [fdeflate](https://crates.io/crates/fdeflate) | 0.3.7 | MIT OR Apache-2.0 |
| [fearless_simd](https://crates.io/crates/fearless_simd) | 1.4.0 | Apache-2.0 OR MIT |
| [fearless_simd_macros](https://crates.io/crates/fearless_simd_macros) | 0.1.0 | Apache-2.0 OR MIT |
| [flate2](https://crates.io/crates/flate2) | 1.1.11 | MIT OR Apache-2.0 |
| [float-cmp](https://crates.io/crates/float-cmp) | 0.9.0 | MIT |
| [foldhash](https://crates.io/crates/foldhash) | 0.2.0 | Zlib |
| [font-types](https://crates.io/crates/font-types) | 0.12.7 | MIT OR Apache-2.0 |
| [fontdb](https://crates.io/crates/fontdb) | 0.23.0 | MIT |
| [getopts](https://crates.io/crates/getopts) | 0.2.24 | MIT OR Apache-2.0 |
| [getrandom](https://crates.io/crates/getrandom) | 0.4.4 | MIT OR Apache-2.0 |
| [glifo](https://crates.io/crates/glifo) | 0.5.0 | Apache-2.0 OR MIT |
| [glow](https://crates.io/crates/glow) | 0.17.0 | MIT OR Apache-2.0 OR Zlib |
| [glutin_wgl_sys](https://crates.io/crates/glutin_wgl_sys) | 0.6.1 | Apache-2.0 |
| [gpu-allocator](https://crates.io/crates/gpu-allocator) | 0.28.0 | MIT OR Apache-2.0 |
| [guillotiere](https://crates.io/crates/guillotiere) | 0.7.0 | MIT OR Apache-2.0 |
| [half](https://crates.io/crates/half) | 2.7.1 | MIT OR Apache-2.0 |
| [harfrust](https://crates.io/crates/harfrust) | 0.15.0 | MIT |
| [hashbrown](https://crates.io/crates/hashbrown) | 0.16.1 | MIT OR Apache-2.0 |
| [hashbrown](https://crates.io/crates/hashbrown) | 0.17.2 | MIT OR Apache-2.0 |
| [image](https://crates.io/crates/image) | 0.25.10 | MIT OR Apache-2.0 |
| [imagesize](https://crates.io/crates/imagesize) | 0.15.0 | MIT |
| [indexmap](https://crates.io/crates/indexmap) | 2.15.0 | Apache-2.0 OR MIT |
| [itertools](https://crates.io/crates/itertools) | 0.15.0 | MIT OR Apache-2.0 |
| [itoa](https://crates.io/crates/itoa) | 1.0.19 | MIT OR Apache-2.0 |
| [khronos-egl](https://crates.io/crates/khronos-egl) | 6.0.0 | MIT OR Apache-2.0 |
| [kittest](https://crates.io/crates/kittest) | 0.5.0 | MIT OR Apache-2.0 |
| [kurbo](https://crates.io/crates/kurbo) | 0.13.2 | Apache-2.0 OR MIT |
| [lazy_static](https://crates.io/crates/lazy_static) | 1.5.1 | MIT OR Apache-2.0 |
| [libc](https://crates.io/crates/libc) | 0.2.192 | MIT OR Apache-2.0 |
| [libloading](https://crates.io/crates/libloading) | 0.8.9 | ISC |
| [libm](https://crates.io/crates/libm) | 0.2.16 | MIT |
| [linebender_resource_handle](https://crates.io/crates/linebender_resource_handle) | 0.1.1 | Apache-2.0 OR MIT |
| [litrs](https://crates.io/crates/litrs) | 1.1.0 | MIT OR Apache-2.0 |
| [lock_api](https://crates.io/crates/lock_api) | 0.4.14 | MIT OR Apache-2.0 |
| [log](https://crates.io/crates/log) | 0.4.35 | MIT OR Apache-2.0 |
| [memchr](https://crates.io/crates/memchr) | 2.8.4 | Unlicense OR MIT |
| [memmap2](https://crates.io/crates/memmap2) | 0.9.12 | MIT OR Apache-2.0 |
| [miniz_oxide](https://crates.io/crates/miniz_oxide) | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| [miniz_oxide](https://crates.io/crates/miniz_oxide) | 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| [moxcms](https://crates.io/crates/moxcms) | 0.8.2 | BSD-3-Clause OR Apache-2.0 |
| [naga](https://crates.io/crates/naga) | 30.0.2 | MIT OR Apache-2.0 |
| [naga-types](https://crates.io/crates/naga-types) | 30.0.2 | MIT OR Apache-2.0 |
| [nohash-hasher](https://crates.io/crates/nohash-hasher) | 0.2.0 | Apache-2.0 OR MIT |
| [num-traits](https://crates.io/crates/num-traits) | 0.2.19 | MIT OR Apache-2.0 |
| [once_cell](https://crates.io/crates/once_cell) | 1.21.4 | MIT OR Apache-2.0 |
| [open](https://crates.io/crates/open) | 5.4.5 | MIT |
| [ordered-float](https://crates.io/crates/ordered-float) | 5.5.1 | MIT |
| [parking_lot](https://crates.io/crates/parking_lot) | 0.12.5 | MIT OR Apache-2.0 |
| [parking_lot_core](https://crates.io/crates/parking_lot_core) | 0.9.12 | MIT OR Apache-2.0 |
| [peniko](https://crates.io/crates/peniko) | 0.6.1 | Apache-2.0 OR MIT |
| [pico-args](https://crates.io/crates/pico-args) | 0.5.0 | MIT |
| [pin-project-lite](https://crates.io/crates/pin-project-lite) | 0.2.19 | Apache-2.0 OR MIT |
| [png](https://crates.io/crates/png) | 0.18.1 | MIT OR Apache-2.0 |
| [pollster](https://crates.io/crates/pollster) | 0.4.0 | Apache-2.0 OR MIT |
| [pollster](https://crates.io/crates/pollster) | 1.0.3 | MIT OR Apache-2.0 |
| [polycool](https://crates.io/crates/polycool) | 0.4.0 | MIT OR Apache-2.0 |
| [presser](https://crates.io/crates/presser) | 0.3.1 | MIT OR Apache-2.0 |
| [proc-macro2](https://crates.io/crates/proc-macro2) | 1.0.107 | MIT OR Apache-2.0 |
| [profiling](https://crates.io/crates/profiling) | 1.0.18 | MIT OR Apache-2.0 |
| [pxfm](https://crates.io/crates/pxfm) | 0.2.3 | BSD-3-Clause OR Apache-2.0 |
| [quick-error](https://crates.io/crates/quick-error) | 2.0.1 | MIT OR Apache-2.0 |
| [quote](https://crates.io/crates/quote) | 1.0.47 | MIT OR Apache-2.0 |
| [range-alloc](https://crates.io/crates/range-alloc) | 0.1.5 | MIT OR Apache-2.0 |
| [raw-window-handle](https://crates.io/crates/raw-window-handle) | 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| [rayon](https://crates.io/crates/rayon) | 1.12.0 | MIT OR Apache-2.0 |
| [rayon-core](https://crates.io/crates/rayon-core) | 1.13.0 | MIT OR Apache-2.0 |
| [read-fonts](https://crates.io/crates/read-fonts) | 0.46.0 | MIT OR Apache-2.0 |
| [renderdoc-sys](https://crates.io/crates/renderdoc-sys) | 1.1.0 | MIT OR Apache-2.0 |
| [resvg](https://crates.io/crates/resvg) | 0.50.0 | Apache-2.0 OR MIT |
| [rfd](https://crates.io/crates/rfd) | 0.18.0 | MIT |
| [rgb](https://crates.io/crates/rgb) | 0.8.53 | MIT |
| [roxmltree](https://crates.io/crates/roxmltree) | 0.21.3 | MIT OR Apache-2.0 |
| [rustc-hash](https://crates.io/crates/rustc-hash) | 1.1.0 | Apache-2.0 OR MIT |
| [rustc-hash](https://crates.io/crates/rustc-hash) | 2.1.5 | Apache-2.0 OR MIT |
| [rustybuzz](https://crates.io/crates/rustybuzz) | 0.20.1 | MIT |
| [scopeguard](https://crates.io/crates/scopeguard) | 1.2.0 | MIT OR Apache-2.0 |
| [self_cell](https://crates.io/crates/self_cell) | 1.3.0 | Apache-2.0 OR GPL-2.0-only |
| [serde](https://crates.io/crates/serde) | 1.0.230 | MIT OR Apache-2.0 |
| [serde_core](https://crates.io/crates/serde_core) | 1.0.230 | MIT OR Apache-2.0 |
| [serde_derive](https://crates.io/crates/serde_derive) | 1.0.230 | MIT OR Apache-2.0 |
| [serde_json](https://crates.io/crates/serde_json) | 1.0.157 | MIT OR Apache-2.0 |
| [serde_spanned](https://crates.io/crates/serde_spanned) | 1.1.3 | MIT OR Apache-2.0 |
| [simd-adler32](https://crates.io/crates/simd-adler32) | 0.3.10 | MIT |
| [simplecss](https://crates.io/crates/simplecss) | 0.2.2 | Apache-2.0 OR MIT |
| [siphasher](https://crates.io/crates/siphasher) | 1.0.6 | MIT OR Apache-2.0 |
| [skrifa](https://crates.io/crates/skrifa) | 0.49.0 | MIT OR Apache-2.0 |
| [slotmap](https://crates.io/crates/slotmap) | 1.1.1 | Zlib |
| [smallvec](https://crates.io/crates/smallvec) | 1.16.7 | MIT OR Apache-2.0 |
| [smol_str](https://crates.io/crates/smol_str) | 0.2.2 | MIT OR Apache-2.0 |
| [spirv](https://crates.io/crates/spirv) | 0.4.0+sdk-1.4.341.0 | Apache-2.0 |
| [stable_deref_trait](https://crates.io/crates/stable_deref_trait) | 1.2.1 | MIT OR Apache-2.0 |
| [static_assertions](https://crates.io/crates/static_assertions) | 1.1.0 | MIT OR Apache-2.0 |
| [strict-num](https://crates.io/crates/strict-num) | 0.1.1 | MIT |
| [svgtypes](https://crates.io/crates/svgtypes) | 0.16.2 | Apache-2.0 OR MIT |
| [syn](https://crates.io/crates/syn) | 2.0.119 | MIT OR Apache-2.0 |
| [syn](https://crates.io/crates/syn) | 3.0.10 | MIT OR Apache-2.0 |
| [synstructure](https://crates.io/crates/synstructure) | 0.14.0 | MIT |
| [tempfile](https://crates.io/crates/tempfile) | 3.27.0 | MIT OR Apache-2.0 |
| [termcolor](https://crates.io/crates/termcolor) | 1.4.1 | Unlicense OR MIT |
| [thiserror](https://crates.io/crates/thiserror) | 2.0.24 | MIT OR Apache-2.0 |
| [thiserror-impl](https://crates.io/crates/thiserror-impl) | 2.0.24 | MIT OR Apache-2.0 |
| [tiff](https://crates.io/crates/tiff) | 0.11.3 | MIT |
| [tiny-skia](https://crates.io/crates/tiny-skia) | 0.12.0 | BSD-3-Clause |
| [tiny-skia-path](https://crates.io/crates/tiny-skia-path) | 0.12.0 | BSD-3-Clause |
| [tinyvec](https://crates.io/crates/tinyvec) | 1.13.3 | Zlib OR Apache-2.0 OR MIT |
| [toml](https://crates.io/crates/toml) | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 |
| [toml_datetime](https://crates.io/crates/toml_datetime) | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |
| [toml_parser](https://crates.io/crates/toml_parser) | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 |
| [tracing](https://crates.io/crates/tracing) | 0.1.45 | MIT |
| [tracing-attributes](https://crates.io/crates/tracing-attributes) | 0.1.32 | MIT |
| [tracing-core](https://crates.io/crates/tracing-core) | 0.1.37 | MIT |
| [ttf-parser](https://crates.io/crates/ttf-parser) | 0.25.1 | MIT OR Apache-2.0 |
| [type-map](https://crates.io/crates/type-map) | 0.5.1 | MIT OR Apache-2.0 |
| [unicode-bidi-mirroring](https://crates.io/crates/unicode-bidi-mirroring) | 0.4.0 | MIT OR Apache-2.0 |
| [unicode-ccc](https://crates.io/crates/unicode-ccc) | 0.4.0 | MIT OR Apache-2.0 |
| [unicode-general-category](https://crates.io/crates/unicode-general-category) | 1.1.0 | Apache-2.0 |
| [unicode-ident](https://crates.io/crates/unicode-ident) | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| [unicode-properties](https://crates.io/crates/unicode-properties) | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| [unicode-script](https://crates.io/crates/unicode-script) | 0.5.9 | MIT OR Apache-2.0 |
| [unicode-segmentation](https://crates.io/crates/unicode-segmentation) | 1.14.0 | MIT OR Apache-2.0 |
| [unicode-width](https://crates.io/crates/unicode-width) | 0.2.3 | MIT OR Apache-2.0 |
| [usvg](https://crates.io/crates/usvg) | 0.50.0 | Apache-2.0 OR MIT |
| [uuid](https://crates.io/crates/uuid) | 1.30.0 | Apache-2.0 OR MIT |
| [vello_common](https://crates.io/crates/vello_common) | 0.4.0 | Apache-2.0 OR MIT |
| [vello_cpu](https://crates.io/crates/vello_cpu) | 0.4.0 | Apache-2.0 OR MIT |
| [web-time](https://crates.io/crates/web-time) | 1.1.0 | MIT OR Apache-2.0 |
| [weezl](https://crates.io/crates/weezl) | 0.1.12 | MIT OR Apache-2.0 |
| [wgpu](https://crates.io/crates/wgpu) | 30.0.2 | MIT OR Apache-2.0 |
| [wgpu-core](https://crates.io/crates/wgpu-core) | 30.0.2 | MIT OR Apache-2.0 |
| [wgpu-core-deps-windows-linux-android](https://crates.io/crates/wgpu-core-deps-windows-linux-android) | 30.0.2 | MIT OR Apache-2.0 |
| [wgpu-hal](https://crates.io/crates/wgpu-hal) | 30.0.2 | MIT OR Apache-2.0 |
| [wgpu-naga-bridge](https://crates.io/crates/wgpu-naga-bridge) | 30.0.2 | MIT OR Apache-2.0 |
| [wgpu-types](https://crates.io/crates/wgpu-types) | 30.0.2 | MIT OR Apache-2.0 |
| [winapi-util](https://crates.io/crates/winapi-util) | 0.1.11 | Unlicense OR MIT |
| [windows](https://crates.io/crates/windows) | 0.62.2 | MIT OR Apache-2.0 |
| [windows-collections](https://crates.io/crates/windows-collections) | 0.3.2 | MIT OR Apache-2.0 |
| [windows-core](https://crates.io/crates/windows-core) | 0.62.2 | MIT OR Apache-2.0 |
| [windows-future](https://crates.io/crates/windows-future) | 0.3.2 | MIT OR Apache-2.0 |
| [windows-implement](https://crates.io/crates/windows-implement) | 0.60.2 | MIT OR Apache-2.0 |
| [windows-interface](https://crates.io/crates/windows-interface) | 0.59.3 | MIT OR Apache-2.0 |
| [windows-link](https://crates.io/crates/windows-link) | 0.2.1 | MIT OR Apache-2.0 |
| [windows-numerics](https://crates.io/crates/windows-numerics) | 0.3.1 | MIT OR Apache-2.0 |
| [windows-result](https://crates.io/crates/windows-result) | 0.4.1 | MIT OR Apache-2.0 |
| [windows-strings](https://crates.io/crates/windows-strings) | 0.5.1 | MIT OR Apache-2.0 |
| [windows-sys](https://crates.io/crates/windows-sys) | 0.52.0 | MIT OR Apache-2.0 |
| [windows-sys](https://crates.io/crates/windows-sys) | 0.59.0 | MIT OR Apache-2.0 |
| [windows-sys](https://crates.io/crates/windows-sys) | 0.61.2 | MIT OR Apache-2.0 |
| [windows-targets](https://crates.io/crates/windows-targets) | 0.52.6 | MIT OR Apache-2.0 |
| [windows-threading](https://crates.io/crates/windows-threading) | 0.2.1 | MIT OR Apache-2.0 |
| [windows_aarch64_msvc](https://crates.io/crates/windows_aarch64_msvc) | 0.52.6 | MIT OR Apache-2.0 |
| [windows_x86_64_msvc](https://crates.io/crates/windows_x86_64_msvc) | 0.52.6 | MIT OR Apache-2.0 |
| [winit](https://crates.io/crates/winit) | 0.30.13 | Apache-2.0 |
| [winnow](https://crates.io/crates/winnow) | 1.0.5 | MIT |
| [yoke](https://crates.io/crates/yoke) | 0.8.4 | Unicode-3.0 |
| [yoke-derive](https://crates.io/crates/yoke-derive) | 0.8.4 | Unicode-3.0 |
| [zerocopy](https://crates.io/crates/zerocopy) | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT |
| [zerocopy-derive](https://crates.io/crates/zerocopy-derive) | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT |
| [zerofrom](https://crates.io/crates/zerofrom) | 0.1.8 | Unicode-3.0 |
| [zerofrom-derive](https://crates.io/crates/zerofrom-derive) | 0.1.8 | Unicode-3.0 |
| [zlib-rs](https://crates.io/crates/zlib-rs) | 0.6.10 | Zlib |
| [zmij](https://crates.io/crates/zmij) | 1.0.23 | MIT |
| [zune-core](https://crates.io/crates/zune-core) | 0.5.6 | MIT OR Apache-2.0 OR Zlib |
| [zune-jpeg](https://crates.io/crates/zune-jpeg) | 0.5.19 | MIT OR Apache-2.0 OR Zlib |
