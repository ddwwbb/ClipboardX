//! Prepare the template once so status item creation needs no runtime image decoder.
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = "../../../assets/brand/tray_icon_macos_template_44.png";
    println!("cargo:rerun-if-changed={path}");
    let template = image::load_from_memory(&fs::read(path)?)?.into_rgba8();
    if template.dimensions() != (44, 44) {
        return Err("unexpected status item template dimensions".into());
    }
    // A black mask has identical straight and premultiplied RGB values.
    if template
        .pixels()
        .any(|p| p[0] != 0 || p[1] != 0 || p[2] != 0)
    {
        return Err("status item template must be a black alpha mask".into());
    }
    let out = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out.join("tray.rgba"), template.as_raw())?;
    // Each byte is the coverage of one layered piece. Compositing happens only when
    // the selected appearance changes, without a runtime SVG parser.
    let mark = "../../../assets/brand/folded_cx.svg";
    println!("cargo:rerun-if-changed={mark}");
    let tree = resvg::usvg::Tree::from_data(&fs::read(mark)?, &Default::default())?;
    let mut weights = vec![0u8; 44 * 44 * 4];
    for (channel, id) in ["cover", "fold", "clasp", "reverse"].iter().enumerate() {
        let node = tree.node_by_id(id).ok_or("missing status icon piece")?;
        let bounds = node
            .abs_layer_bounding_box()
            .ok_or("empty status icon piece")?;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(176, 176).ok_or("invalid icon size")?;
        let transform =
            resvg::tiny_skia::Transform::from_scale(4., 4.).pre_translate(bounds.x(), bounds.y());
        resvg::render_node(node, transform, &mut pixmap.as_mut())
            .ok_or("cannot rasterize status icon piece")?;
        for (i, pixel) in weights.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let origin = (i / 44 * 176 + i % 44) * 4;
            let mut sum = 0u16;
            for y in 0..4 {
                for x in 0..4 {
                    sum += u16::from(pixmap.pixels()[origin + y * 176 + x].alpha());
                }
            }
            pixel[channel] = ((sum + 8) / 16) as u8;
        }
    }
    fs::write(out.join("tray-color.weights"), weights)?;
    let mono_mark = "../../../assets/brand/brand_mark_mono.svg";
    println!("cargo:rerun-if-changed={mono_mark}");
    let mono_tree = resvg::usvg::Tree::from_data(&fs::read(mono_mark)?, &Default::default())?;
    let mut mono_pixmap = resvg::tiny_skia::Pixmap::new(176, 176).ok_or("invalid icon size")?;
    resvg::render(
        &mono_tree,
        resvg::tiny_skia::Transform::from_scale(4., 4.),
        &mut mono_pixmap.as_mut(),
    );
    let mut mono_alpha = vec![0u8; 44 * 44];
    for (i, out_a) in mono_alpha.iter_mut().enumerate() {
        let origin = (i / 44 * 176 + i % 44) * 4;
        let mut sum = 0u16;
        for y in 0..4 {
            for x in 0..4 {
                sum += u16::from(mono_pixmap.pixels()[origin + y * 176 + x].alpha());
            }
        }
        *out_a = ((sum + 8) / 16) as u8;
    }
    fs::write(out.join("tray-mono.alpha"), mono_alpha)?;
    let native_svg = "../../../assets/brand/tray_icon_macos_template.svg";
    println!("cargo:rerun-if-changed={native_svg}");
    let native_tree = resvg::usvg::Tree::from_data(&fs::read(native_svg)?, &Default::default())?;
    let mark_x = native_tree
        .node_by_id("mark-x")
        .ok_or("missing native mark-x piece")?;
    let mark_bounds = mark_x
        .abs_layer_bounding_box()
        .ok_or("empty native mark-x piece")?;
    let mut x_pixmap = resvg::tiny_skia::Pixmap::new(176, 176).ok_or("invalid icon size")?;
    // ViewBox is 44x44 so scaling by 4 maps directly onto 176x176.
    let x_transform = resvg::tiny_skia::Transform::from_scale(4., 4.)
        .pre_translate(mark_bounds.x(), mark_bounds.y());
    resvg::render_node(mark_x, x_transform, &mut x_pixmap.as_mut())
        .ok_or("cannot rasterize native mark-x piece")?;
    let mut native_x = vec![0u8; 44 * 44];
    for (i, out_a) in native_x.iter_mut().enumerate() {
        let origin = (i / 44 * 176 + i % 44) * 4;
        let mut sum = 0u16;
        for y in 0..4 {
            for x in 0..4 {
                sum += u16::from(x_pixmap.pixels()[origin + y * 176 + x].alpha());
            }
        }
        *out_a = ((sum + 8) / 16) as u8;
    }
    fs::write(out.join("tray-native-x.alpha"), native_x)?;
    Ok(())
}
