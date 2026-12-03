use std::{fs, path::Path};

fn pq_eotf(e: f32) -> f32 {
    let (m1, m2, c1, c2, c3) = (0.1593017578125f32, 78.84375f32, 0.8359375f32, 18.8515625f32, 18.6875f32);
    let p = e.max(0.0).powf(1.0 / m2);
    10000.0 * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}

fn y709(c: [f32; 3]) -> f32 { 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] }

fn stats(mut v: Vec<f32>) -> (f32, f32, f32, f32) {
    let mean = v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    (mean as f32, q(0.999), q(0.9999), *v.last().unwrap())
}

fn chunk_info(path: &Path) -> String {
    let b = fs::read(path).unwrap();
    let mut out = vec![];
    for tag in [&b"cICP"[..], b"mDCV", b"cLLI", b"colr", b"clli", b"mdcv", b"av1C", b"pixi"] {
        if let Some(i) = b.windows(4).position(|w| w == tag) {
            let d = &b[i + 4..(i + 16).min(b.len())];
            let s = match tag {
                b"cICP" => format!("cICP={}/{}/{} full={}", d[0], d[1], d[2], d[3]),
                b"av1C" => {
                    let x = d[2];
                    format!("av1C high_bd={} twelve={} mono={} ss_x={} ss_y={}", x >> 6 & 1, x >> 5 & 1, x >> 4 & 1, x >> 3 & 1, x >> 2 & 1)
                }
                b"colr" if &d[0..4] == b"nclx" => format!("colr nclx {}/{}/{} full={}", u16::from_be_bytes([d[4], d[5]]), u16::from_be_bytes([d[6], d[7]]), u16::from_be_bytes([d[8], d[9]]), d[10] >> 7),
                b"clli" => format!("clli MaxCLL={} MaxFALL={}", u16::from_be_bytes([d[0], d[1]]), u16::from_be_bytes([d[2], d[3]])),
                b"cLLI" => format!("cLLI MaxCLL={} MaxFALL={}", u32::from_be_bytes([d[0], d[1], d[2], d[3]]) / 10000, u32::from_be_bytes([d[4], d[5], d[6], d[7]]) / 10000),
                _ => format!("{}", String::from_utf8_lossy(tag)),
            };
            out.push(s);
        }
    }
    out.join(" | ")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let reff = fs::read(&args[1]).unwrap();
    let w = u32::from_le_bytes(reff[0..4].try_into().unwrap()) as usize;
    let h = u32::from_le_bytes(reff[4..8].try_into().unwrap()) as usize;
    let rf: Vec<f32> = reff[8..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    let ref_y: Vec<f32> = rf.chunks_exact(3).map(|c| y709([c[0], c[1], c[2]])).collect();
    let neg = rf.chunks_exact(3).filter(|c| c.iter().any(|v| *v < -0.01)).count();
    let (m, p999, p9999, mx) = stats(ref_y.clone());
    println!("REF JXR {w}x{h}: mean {m:.1} nits, p99.9 {p999:.0}, p99.99 {p9999:.0}, max {mx:.0}; pixels with negative scRGB channel: {:.2}%", 100.0 * neg as f64 / (w * h) as f64);

    let m2020to709 = [[1.660491f32, -0.587641, -0.072850], [-0.124550, 1.132900, -0.008349], [-0.018151, -0.100579, 1.118730]];
    for p in &args[2..] {
        let path = Path::new(p);
        println!("\n== {}", path.file_name().unwrap().to_string_lossy());
        println!("   container: {}", chunk_info(path));
        if p.ends_with(".jpg") { continue; }
        let img = theia_codecs::load_image_from_path(path).unwrap();
        println!("   theia: {}x{} bits {} color '{}' cicp {:?}", img.width, img.height, img.source.bit_depth, img.color, img.source.cicp.as_ref().map(|c| (c.color_primaries, c.transfer_characteristics, c.matrix_coefficients, c.full_range)));
        assert_eq!((img.width as usize, img.height as usize), (w, h));
        let e: Vec<f32> = (0..w * h).flat_map(|i| img.samples.rgba(i)).collect();
        let mut ys = Vec::with_capacity(w * h);
        let mut rel = Vec::new();
        let mut chroma = Vec::new();
        for i in 0..w * h {
            let c2020 = [pq_eotf(e[i * 4]), pq_eotf(e[i * 4 + 1]), pq_eotf(e[i * 4 + 2])];
            let c: [f32; 3] = std::array::from_fn(|r| m2020to709[r][0] * c2020[0] + m2020to709[r][1] * c2020[1] + m2020to709[r][2] * c2020[2]);
            let y = y709(c);
            ys.push(y);
            let ry = ref_y[i];
            if ry > 1.0 {
                rel.push((y - ry).abs() / ry);
                let r = &rf[i * 3..i * 3 + 3];
                let rs = r[0] + r[1] + r[2];
                let s = c[0] + c[1] + c[2];
                if rs > 3.0 && s > 3.0 {
                    chroma.push(((c[0] / s - r[0] / rs).powi(2) + (c[1] / s - r[1] / rs).powi(2)).sqrt());
                }
            }
        }
        let (m, p999, p9999, mx) = stats(ys);
        println!("   luminance: mean {m:.1} nits, p99.9 {p999:.0}, p99.99 {p9999:.0}, max {mx:.0}");
        let (rm, r999, _, rmax) = stats(rel.clone());
        rel.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("   per-pixel |dY|/Y vs JXR (Y>1 nit): mean {:.2}%, median {:.2}%, p99 {:.2}%, p99.9 {:.2}%, max {:.1}%", rm * 100.0, rel[rel.len() / 2] * 100.0, rel[(rel.len() as f64 * 0.99) as usize] * 100.0, r999 * 100.0, rmax * 100.0);
        let (cm, c999, _, _) = stats(chroma.clone());
        chroma.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("   rgb-chromaticity distance: mean {:.4}, p99 {:.4}, p99.9 {:.4}", cm, chroma[(chroma.len() as f64 * 0.99) as usize], c999);
    }
}
