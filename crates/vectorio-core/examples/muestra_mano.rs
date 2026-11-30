//! Hojas de muestra de las manos de Vectorio: un SVG A4 por propuesta, listo para plotear,
//! su vista previa en PNG y una comparativa de las manos.
//!
//!     cargo run -p vectorio-core --example muestra_mano --release [carpeta]
use std::fmt::Write as _;
use std::path::PathBuf;
use vectorio_core::mano::{self, Hand, Opts};
use vectorio_core::{font, p, Align, FontStyle, Polyline, TextSpec};

const PEN_MM: f64 = 0.35;

fn place(page: &mut Vec<Polyline>, lines: Vec<Polyline>, x: f64, y: f64) {
    page.extend(lines.into_iter().map(|l| l.into_iter().map(|q| q + p(x, y)).collect()));
}

fn svg(lines: &[Polyline], w: f64, h: f64) -> String {
    let mut s = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}"><g fill="none" stroke="#1d2a5b" stroke-width="{PEN_MM}" stroke-linecap="round" stroke-linejoin="round">"##
    );
    for l in lines {
        s.push_str("<polyline points=\"");
        for q in l {
            write!(s, "{:.3},{:.3} ", q.x, q.y).unwrap();
        }
        s.push_str("\"/>");
    }
    s.push_str("</g></svg>");
    s
}

/// Vista previa: trazo redondeado del grosor del rotulador sobre papel crudo.
fn png(lines: &[Polyline], w: f64, h: f64, px_mm: f64, path: &PathBuf) {
    let (iw, ih) = ((w * px_mm) as usize, (h * px_mm) as usize);
    let mut cov = vec![0f32; iw * ih];
    let r = (PEN_MM * px_mm / 2.0).max(0.6);
    for l in lines {
        for s in l.windows(2) {
            let (a, b) = (s[0] * px_mm, s[1] * px_mm);
            let (x0, x1) = ((a.x.min(b.x) - r - 1.0).max(0.0) as usize, ((a.x.max(b.x) + r + 2.0) as usize).min(iw));
            let (y0, y1) = ((a.y.min(b.y) - r - 1.0).max(0.0) as usize, ((a.y.max(b.y) + r + 2.0) as usize).min(ih));
            let ab = b - a;
            let len2 = ab.dot(ab).max(1e-12);
            for y in y0..y1 {
                for x in x0..x1 {
                    let q = p(x as f64 + 0.5, y as f64 + 0.5);
                    let t = ((q - a).dot(ab) / len2).clamp(0.0, 1.0);
                    let d = q.dist(a + ab * t);
                    let c = (r + 0.5 - d).clamp(0.0, 1.0) as f32;
                    let v = &mut cov[y * iw + x];
                    *v = v.max(c);
                }
            }
        }
    }
    let (paper, ink) = ([246.0f32, 242.0, 232.0], [29.0f32, 42.0, 91.0]);
    let img = image::RgbImage::from_fn(iw as u32, ih as u32, |x, y| {
        let c = cov[y as usize * iw + x as usize];
        image::Rgb(std::array::from_fn(|i| (paper[i] * (1.0 - c) + ink[i] * c) as u8))
    });
    img.save(path).unwrap();
}

fn sheet(h: &Hand, letter: char) -> Vec<Polyline> {
    let mut page = Vec::new();
    let o = |x_mm: f64, seed: u64, wrap_mm: f64| Opts { x_mm, seed, wrap_mm, ..Default::default() };
    let mut y = 12.0;
    let mut row = |page: &mut Vec<Polyline>, text: &str, opts: Opts, after: f64| {
        let lines = h.write(text, &opts);
        let bottom = lines.iter().flatten().fold(0.0f64, |m, q| m.max(q.y));
        place(page, lines, 15.0, y);
        y += bottom + after;
    };
    row(&mut page, &format!("propuesta {letter}: {}", h.name.to_lowercase()), o(6.5, 3, 0.0), 8.0);
    row(&mut page, "El veloz murciélago hindú comía feliz cardillo y kiwi. La cigüeña tocaba el saxofón detrás del palenque de paja.", o(4.0, 5, 180.0), 6.0);
    row(&mut page, "minimum ballena ovillo bebé quizás ojalá hamburguesa", o(5.0, 7, 180.0), 6.0);
    row(&mut page, "ABCDEFGHIJKLMNÑOPQRSTUVWXYZ 0123456789", o(4.5, 9, 180.0), 6.0);
    row(&mut page, "Vectorio - Plotter A3, 28 de Noviembre de 2026. Ávila, Écija y Úbeda", o(4.5, 10, 180.0), 6.0);
    row(&mut page, "vectorio vectorio vectorio vectorio", o(6.0, 11, 180.0), 6.0);
    let carta = "Querida Ana: te escribo desde la mesa de la cocina, con el café ya frío y la ventana abierta. El plotter dibuja despacio, letra a letra, y parece que alguien de verdad estuviera escribiendo esta carta. ¿Lo notas? ¡Yo sí! Un abrazo grande (y 3 besos).";
    row(&mut page, carta, o(3.0, 13, 180.0), 6.0);
    row(&mut page, carta, o(1.8, 17, 180.0), 0.0);
    page
}

fn main() {
    let folder = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/mano"));
    std::fs::create_dir_all(&folder).unwrap();
    let ids = ["clasica", "moderna", "rotulador", "pulso"];
    let mut cmp = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        let h = mano::builtin(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        let letter = ['a', 'b', 'c', 'd'][i];
        let page = sheet(&h, letter);
        let name = format!("propuesta-{letter}-{id}");
        std::fs::write(folder.join(format!("{name}.svg")), svg(&page, 210.0, 297.0)).unwrap();
        png(&page, 210.0, 297.0, 6.0, &folder.join(format!("{name}.png")));
        let mut det = Vec::new();
        let flat = Opts { x_mm: 9.0, pulse: 0.0, seed: 1, ..Default::default() };
        place(&mut det, h.write("a b c d e f g h i j k l m", &flat), 6.0, 2.0);
        place(&mut det, h.write("n o p q r s t u v w x y z", &flat), 6.0, 48.0);
        place(&mut det, h.write("ese casas oso ross vivo arroz", &flat), 6.0, 94.0);
        place(&mut det, h.write("A B C D E F G H I J K L M", &flat), 6.0, 140.0);
        place(&mut det, h.write("N O P Q R S T U V W X Y Z", &flat), 6.0, 186.0);
        place(&mut det, h.write("0 1 2 3 4 5 6 7 8 9 ( ) « » & € /", &flat), 6.0, 232.0);
        place(&mut det, h.write("Ana Hugo Mar Raúl Kiko Luna Ulises Yolanda", &flat), 6.0, 278.0);
        png(&det, 300.0, 325.0, 5.0, &folder.join(format!("detalle-{id}.png")));
        let mut ces = Vec::new();
        let words = "casa coco acción pecas once tacto cerca roce fácil cicatriz ecce";
        place(&mut ces, h.write(words, &Opts { x_mm: 7.0, pulse: 0.0, seed: 1, wrap_mm: 280.0, ..Default::default() }), 6.0, 0.0);
        place(&mut ces, h.write(words, &Opts { x_mm: 7.0, seed: 4, wrap_mm: 280.0, ..Default::default() }), 6.0, 50.0);
        png(&ces, 290.0, 100.0, 5.0, &folder.join(format!("letra-c-{id}.png")));
        let zoom = h.write("ecce pecas oca", &Opts { x_mm: 16.0, pulse: 0.0, seed: 1, ..Default::default() });
        png(&zoom, 240.0, 60.0, 4.0, &folder.join(format!("letra-c-zoom-{id}.png")));
        for (k, y0) in [0.0, 95.0].into_iter().enumerate() {
            let crop: Vec<Polyline> = page.iter().map(|l| l.iter().map(|q| *q - p(0.0, y0)).collect()).collect();
            png(&crop, 210.0, 100.0, 7.0, &folder.join(format!("{name}-zona{}.png", k + 1)));
        }
        let strokes = page.len();
        println!("{name}: {strokes} trazos");
        place(&mut cmp, h.write(&format!("{}. El plotter escribe como una mano de verdad", letter.to_ascii_uppercase()), &Opts { x_mm: 6.0, seed: 21, ..Default::default() }), 10.0, 6.0 + i as f64 * 30.0);
    }
    // Tal como las compone la app: caja justificada con guionado, tamaño = mayúsculas.
    let mut caja = Vec::new();
    let texto = "Querida Ana: te escribo desde la mesa de la cocina, con el café ya frío y la ventana abierta. El plotter dibuja despacio, letra a letra, y parece que alguien de verdad estuviera escribiendo esta carta. ¿Lo notas? ¡Yo sí! Un abrazo (y 3 besos) @vectorio #plotter";
    for (i, style) in [FontStyle::ManoClasica, FontStyle::ManoModerna, FontStyle::ManoRotulador, FontStyle::ManoPulso].into_iter().enumerate() {
        let spec = TextSpec { text: texto.into(), style, size_mm: 5.0, align: Align::Justify, hyphenate: true, wrap_mm: 84.0, frame_height_mm: 120.0, slant_deg: 0.0, ..Default::default() };
        place(&mut caja, font::layout(&spec), 6.0 + i as f64 * 92.0, 6.0);
        let frame = vec![p(0.0, 0.0), p(84.0, 0.0), p(84.0, 120.0), p(0.0, 120.0), p(0.0, 0.0)];
        place(&mut caja, vec![frame], 6.0 + i as f64 * 92.0, 6.0);
    }
    png(&caja, 376.0, 132.0, 6.0, &folder.join("app-caja.png"));
    std::fs::write(folder.join("comparativa.svg"), svg(&cmp, 280.0, 126.0)).unwrap();
    png(&cmp, 280.0, 126.0, 8.0, &folder.join("comparativa.png"));
    println!("Muestras en {}", folder.display());
}
