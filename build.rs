#![allow(non_snake_case)]

use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};
use std::{env, error::Error, fs, path::PathBuf};

const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=assets/MacroStudio.svg");
    println!("cargo:rerun-if-changed=assets/MacroStudio.rc");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let Out = PathBuf::from(env::var_os("OUT_DIR").ok_or("Missing Cargo output directory")?);
    let Design = usvg::Tree::from_data(
        include_bytes!("assets/MacroStudio.svg"),
        &usvg::Options::default(),
    )?;
    let mut Directory = vec![0, 0, 1, 0];
    Directory.extend((SIZES.len() as u16).to_le_bytes());
    let mut Images = Vec::new();

    for size in SIZES {
        let mut Frame = Pixmap::new(size, size).ok_or("Invalid icon size")?;
        let Scale = size as f32 / Design.size().width();
        resvg::render(
            &Design,
            Transform::from_scale(Scale, Scale),
            &mut Frame.as_mut(),
        );
        let Png = Frame.encode_png()?;

        if size == 96 {
            fs::write(Out.join("MacroStudio.png"), &Png)?;
        }

        // ICO stores one 16-byte entry per PNG. A zero dimension means 256 pixels.
        let Offset = 6 + SIZES.len() * 16 + Images.len();
        Directory.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        Directory.extend((Png.len() as u32).to_le_bytes());
        Directory.extend((Offset as u32).to_le_bytes());
        Images.extend(Png);
    }
    Directory.extend(Images);
    fs::write(Out.join("MacroStudio.ico"), Directory)?;

    let Header = format!(
        "#define VERSION_NUMBERS {},{},{},0\n#define VERSION_STRING \"{}\"\n#define PUBLISHER \"{}\"\n",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_AUTHORS")
    );
    fs::write(Out.join("version.h"), Header)?;

    embed_resource::compile("assets/MacroStudio.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Compile Windows icon and version resources");
    Ok(())
}
