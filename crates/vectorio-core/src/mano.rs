//! Vectorio · Mano: tipografía manuscrita propia, pensada para el plotter.
//!
//! Cada mano se describe en un archivo de texto editable (`fonts/mano/*.txt`). Una letra
//! es un trazo principal (y, si hace falta, otros trazos) en una rejilla con la línea base
//! en y = 0 y la altura de x en `x` (10 por defecto). Además dice por dónde entra y por
//! dónde sale, para que el enlace con la letra vecina sea una regla y no una adivinanza:
//!
//! - `entrada=pico`: el enlace sube hasta el primer punto y la letra baja desde ahí (i, u, t).
//! - `entrada=sobre`: el enlace llega por arriba, de izquierda a derecha, y la letra vuelve
//!   hacia la izquierda (a, c, d, g, o, q).
//! - `entrada=encima`: el enlace sube por fuera del lado izquierdo, pasa por encima de la
//!   letra y baja hasta su primer punto, formando un gancho (c). Así nunca cierra un ojo
//!   que la confunda con una e.
//! - `entrada=suave`: el enlace continúa la dirección con la que empieza la letra (e, l, b).
//! - `salida=baja` / `salida=alta`: la letra suelta el trazo junto a la línea base o a la
//!   altura de x (o, v, w, b).
//!
//! En un trazo, `!x,y` marca una esquina y `]` separa la cola de salida: se dibuja cuando la
//! letra se enlaza con la siguiente o cuando la mano conserva los remates (`colas=si`). Los
//! trazos `luego` (puntos de la i, travesaños de la t, tildes) se dibujan al acabar la
//! palabra, como hace una persona, sin levantar el rotulador en mitad de ella.
//!
//! Una letra puede repetirse para dar variantes; al escribir se alternan sin repetir la misma
//! forma dos veces seguidas. `base <mano>` hereda las letras de otra mano y permite
//! redefinir solo algunas.

use crate::geom::{catmull_rom, p, Polyline, Rng, P};
use std::collections::{HashMap, HashSet};

/// Manos incluidas: (identificador, archivo).
pub const SOURCES: [(&str, &str); 4] = [
    ("pulso", include_str!("../fonts/mano/pulso.txt")),
    ("clasica", include_str!("../fonts/mano/clasica.txt")),
    ("moderna", include_str!("../fonts/mano/moderna.txt")),
    ("rotulador", include_str!("../fonts/mano/rotulador.txt")),
];

/// Carga una de las manos incluidas.
pub fn builtin(id: &str) -> Result<Hand, String> {
    let src = SOURCES.iter().find(|s| s.0 == id).ok_or_else(|| format!("no existe la mano «{id}»"))?.1;
    Hand::parse(src, &|base| builtin(base).ok())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    No,
    Pico,
    Sobre,
    Encima,
    Suave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    No,
    Baja,
    Alta,
}

/// Puntos de control (esquina = no se suaviza) y comienzo de la cola de salida.
#[derive(Clone, Debug, Default)]
pub struct Stroke {
    pub pts: Vec<(P, bool)>,
    pub tail: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub adv: f64,
    pub entry: Entry,
    pub exit: Exit,
    pub strokes: Vec<Stroke>,
    pub later: Vec<Stroke>,
}

impl Default for Glyph {
    fn default() -> Self {
        Glyph { adv: 6.0, entry: Entry::No, exit: Exit::No, strokes: vec![], later: vec![] }
    }
}

#[derive(Clone, Debug)]
pub struct Hand {
    pub name: String,
    /// Altura de x en unidades de la rejilla.
    pub x: f64,
    /// Altura de las mayúsculas en unidades.
    pub cap: f64,
    /// Escala de ascendentes y descendentes (1 = como están dibujados).
    pub asc_k: f64,
    pub desc_k: f64,
    /// Escala horizontal de toda la letra.
    pub width_k: f64,
    pub slant_deg: f64,
    /// Probabilidad de enlazar tras una salida baja y tras una alta.
    pub join: f64,
    pub join_high: f64,
    /// Conserva la cola de salida aunque la letra no se enlace (remate).
    pub tails: bool,
    /// Longitud del trazo de entrada al comienzo de palabra (0 = sin entrada).
    pub lead_in: f64,
    /// La entrada también sube hasta las letras que empiezan por arriba (t, b, h, k, l).
    pub lead_in_high: bool,
    /// Cantidad de variación natural por defecto.
    pub jitter: f64,
    pub space: f64,
    /// Espacio adicional entre letras, en unidades.
    pub tracking: f64,
    pub glyphs: HashMap<char, Vec<Glyph>>,
}

impl Default for Hand {
    fn default() -> Self {
        Hand {
            name: "Mano".into(),
            x: 10.0,
            cap: 16.0,
            asc_k: 1.0,
            desc_k: 1.0,
            width_k: 1.0,
            slant_deg: 0.0,
            join: 1.0,
            join_high: 1.0,
            tails: true,
            lead_in: 0.0,
            lead_in_high: true,
            jitter: 1.0,
            space: 5.0,
            tracking: 0.0,
            glyphs: HashMap::new(),
        }
    }
}

fn num(v: &str) -> Result<f64, String> {
    v.replace(',', ".").parse().map_err(|_| format!("«{v}» no es un número"))
}

fn point(t: &str) -> Result<(P, bool), String> {
    let (corner, t) = match t.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let (x, y) = t.split_once(',').ok_or_else(|| format!("«{t}» no es un punto x,y"))?;
    Ok((p(x.parse().map_err(|_| format!("«{t}» no es un punto"))?, y.parse().map_err(|_| format!("«{t}» no es un punto"))?), corner))
}

impl Hand {
    /// Lee una mano. `resolve` da las manos que se pueden heredar con `base`.
    pub fn parse(src: &str, resolve: &dyn Fn(&str) -> Option<Hand>) -> Result<Hand, String> {
        let mut h = Hand::default();
        let mut own: HashSet<char> = HashSet::new();
        let mut cur: Option<(char, Glyph)> = None;
        let flush = |h: &mut Hand, own: &mut HashSet<char>, cur: &mut Option<(char, Glyph)>| {
            if let Some((c, g)) = cur.take() {
                if own.insert(c) {
                    h.glyphs.insert(c, vec![g]);
                } else {
                    h.glyphs.entry(c).or_default().push(g);
                }
            }
        };
        for (n, raw) in src.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: String| format!("línea {}: {m}", n + 1);
            let mut toks = line.split_whitespace();
            let head = toks.next().unwrap_or_default();
            match head {
                "fuente" => h.name = toks.collect::<Vec<_>>().join(" "),
                "base" => {
                    let id = toks.next().ok_or_else(|| err("falta el nombre de la mano base".into()))?;
                    h.glyphs = resolve(id).ok_or_else(|| err(format!("no encuentro la mano «{id}»")))?.glyphs;
                }
                "medidas" | "estilo" => {
                    for t in toks {
                        let (k, v) = t.split_once('=').ok_or_else(|| err(format!("«{t}» debería ser clave=valor")))?;
                        h.set(k, v).map_err(err)?;
                    }
                }
                "letra" => {
                    flush(&mut h, &mut own, &mut cur);
                    let tok = toks.next().ok_or_else(|| err("falta la letra".into()))?;
                    let mut chars = tok.chars();
                    let c = chars.next().unwrap();
                    if chars.next().is_some() {
                        return Err(err(format!("«{tok}» debería ser un solo carácter")));
                    }
                    let mut g = Glyph::default();
                    for t in toks {
                        let (k, v) = t.split_once('=').ok_or_else(|| err(format!("«{t}» debería ser clave=valor")))?;
                        match k {
                            "ancho" => g.adv = num(v).map_err(err)?,
                            "entrada" => {
                                g.entry = match v {
                                    "pico" => Entry::Pico,
                                    "sobre" => Entry::Sobre,
                                    "encima" => Entry::Encima,
                                    "suave" => Entry::Suave,
                                    "no" => Entry::No,
                                    _ => return Err(err(format!("entrada «{v}»: usa pico, sobre, encima, suave o no"))),
                                }
                            }
                            "salida" => {
                                g.exit = match v {
                                    "baja" => Exit::Baja,
                                    "alta" => Exit::Alta,
                                    "no" => Exit::No,
                                    _ => return Err(err(format!("salida «{v}»: usa baja, alta o no"))),
                                }
                            }
                            _ => return Err(err(format!("no conozco «{k}» en una letra"))),
                        }
                    }
                    cur = Some((c, g));
                }
                "trazo" | "luego" => {
                    let g = &mut cur.as_mut().ok_or_else(|| err("trazo fuera de una letra".into()))?.1;
                    let mut s = Stroke::default();
                    for t in toks {
                        if t == "]" {
                            s.tail = Some(s.pts.len());
                        } else {
                            s.pts.push(point(t).map_err(err)?);
                        }
                    }
                    if s.pts.is_empty() {
                        return Err(err("trazo sin puntos".into()));
                    }
                    if head == "trazo" {
                        g.strokes.push(s);
                    } else {
                        g.later.push(s);
                    }
                }
                _ => return Err(err(format!("no entiendo «{head}»"))),
            }
        }
        flush(&mut h, &mut own, &mut cur);
        Ok(h)
    }

    fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "x" => self.x = num(v)?,
            "mayus" => self.cap = num(v)?,
            "asc" => self.asc_k = num(v)?,
            "desc" => self.desc_k = num(v)?,
            "ancho" => self.width_k = num(v)?,
            "inclinacion" => self.slant_deg = num(v)?,
            "enlace" => self.join = num(v)?,
            "enlace_alto" => self.join_high = num(v)?,
            "colas" => self.tails = matches!(v, "si" | "sí"),
            "entrada" => self.lead_in = num(v)?,
            "entrada_alta" => self.lead_in_high = matches!(v, "si" | "sí"),
            "pulso" => self.jitter = num(v)?,
            "espacio" => self.space = num(v)?,
            "interletra" => self.tracking = num(v)?,
            _ => return Err(format!("no conozco la medida «{k}»")),
        }
        Ok(())
    }

    fn metric(&self, q: P) -> P {
        let y = if q.y > self.x {
            self.x + (q.y - self.x) * self.asc_k
        } else if q.y < 0.0 {
            q.y * self.desc_k
        } else {
            q.y
        };
        p(q.x * self.width_k, y)
    }

    /// Avance nominal de un carácter, en unidades de la rejilla.
    pub fn adv(&self, c: char) -> f64 {
        if c == ' ' {
            return self.space;
        }
        match self.lookup(c) {
            Some((vars, _)) => vars[0].adv * self.width_k + self.tracking,
            None => self.space * 0.6,
        }
    }

    fn lookup(&self, c: char) -> Option<(&[Glyph], Option<Accent>)> {
        if let Some(v) = self.glyphs.get(&c) {
            return Some((v, None));
        }
        let (base, accent) = decompose(c);
        let accent = accent?;
        self.glyphs.get(&base).map(|v| (v.as_slice(), Some(accent)))
    }
}

#[derive(Clone, Copy, Debug)]
enum Accent {
    Acute,
    Grave,
    Diaeresis,
    Tilde,
    Circumflex,
    Cedilla,
}

fn decompose(c: char) -> (char, Option<Accent>) {
    use Accent::*;
    let (b, a) = match c {
        'á' => ('a', Acute),
        'é' => ('e', Acute),
        'í' => ('i', Acute),
        'ó' => ('o', Acute),
        'ú' => ('u', Acute),
        'à' => ('a', Grave),
        'è' => ('e', Grave),
        'ì' => ('i', Grave),
        'ò' => ('o', Grave),
        'ù' => ('u', Grave),
        'ä' => ('a', Diaeresis),
        'ë' => ('e', Diaeresis),
        'ï' => ('i', Diaeresis),
        'ö' => ('o', Diaeresis),
        'ü' => ('u', Diaeresis),
        'â' => ('a', Circumflex),
        'ê' => ('e', Circumflex),
        'î' => ('i', Circumflex),
        'ô' => ('o', Circumflex),
        'û' => ('u', Circumflex),
        'ñ' => ('n', Tilde),
        'ç' => ('c', Cedilla),
        'Á' => ('A', Acute),
        'É' => ('E', Acute),
        'Í' => ('I', Acute),
        'Ó' => ('O', Acute),
        'Ú' => ('U', Acute),
        'Ü' => ('U', Diaeresis),
        'Ñ' => ('N', Tilde),
        'Ç' => ('C', Cedilla),
        _ => return (c, None),
    };
    (b, Some(a))
}

fn accent_strokes(a: Accent, cx: f64, top: f64) -> Vec<Stroke> {
    let s = |pts: &[(f64, f64, bool)]| Stroke { pts: pts.iter().map(|&(x, y, c)| (p(cx + x, top + y), c)).collect(), tail: None };
    match a {
        Accent::Acute => vec![s(&[(-0.7, 0.2, false), (1.3, 3.0, false)])],
        Accent::Grave => vec![s(&[(-1.1, 3.0, false), (0.8, 0.2, false)])],
        Accent::Diaeresis => vec![s(&[(-1.7, 0.8, false), (-1.4, 1.3, false)]), s(&[(1.3, 0.8, false), (1.6, 1.3, false)])],
        Accent::Tilde => vec![s(&[(-2.4, 0.5, false), (-1.3, 1.7, false), (0.0, 1.1, false), (1.2, 0.5, false), (2.4, 1.6, false)])],
        Accent::Circumflex => vec![s(&[(-1.8, 0.2, false), (0.0, 2.4, true), (1.8, 0.2, false)])],
        Accent::Cedilla => {
            let t = -top;
            vec![s(&[(0.2, t + 0.3, false), (0.0, t - 1.3, true), (1.4, t - 2.2, false), (1.0, t - 3.6, false), (-0.8, t - 3.8, false)])]
        }
    }
}

/// Trazo suavizado: Catmull-Rom centrípeta por tramos entre esquinas.
fn render(pts: &[(P, bool)]) -> Polyline {
    if pts.len() < 2 {
        let q = pts.first().map(|q| q.0).unwrap_or_default();
        // Un punto solo se dibuja como un toque mínimo.
        return vec![q, q + p(0.15, 0.15)];
    }
    let mut out: Polyline = Vec::new();
    let mut run: Vec<P> = vec![pts[0].0];
    let flush = |run: &[P], out: &mut Polyline| {
        let seg = if run.len() >= 3 { catmull_rom(run, 8, false) } else { run.to_vec() };
        let skip = usize::from(!out.is_empty());
        out.extend(seg.into_iter().skip(skip));
    };
    for &(q, corner) in &pts[1..] {
        run.push(q);
        if corner {
            flush(&run, &mut out);
            run = vec![q];
        }
    }
    if run.len() >= 2 {
        flush(&run, &mut out);
    }
    out
}

fn unit(d: P) -> P {
    let l = d.len();
    if l < 1e-9 {
        p(1.0, 0.0)
    } else {
        d * (1.0 / l)
    }
}

/// Dirección con la que termina una polilínea.
fn dir_end(l: &[P]) -> P {
    let e = l[l.len() - 1];
    let q = l.iter().rev().find(|q| q.dist(e) > 0.35).copied().unwrap_or(l[0]);
    unit(e - q)
}

/// Dirección con la que empieza una polilínea.
fn dir_start(l: &[P]) -> P {
    let s = l[0];
    let q = l.iter().find(|q| q.dist(s) > 0.35).copied().unwrap_or(l[l.len() - 1]);
    unit(q - s)
}

/// Enlace curvo entre `a` (saliendo con dirección `ta`) y `b` (llegando con `tb`), sin los extremos.
fn bridge(a: P, ta: P, b: P, tb: P) -> Vec<P> {
    let d = a.dist(b);
    if d < 0.05 {
        return vec![];
    }
    let k = d * 0.42;
    let (c1, c2) = (a + ta * k, b - tb * k);
    let n = ((d / 0.4).ceil() as usize).clamp(6, 40);
    (1..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            a * (u * u * u) + c1 * (3.0 * u * u * t) + c2 * (3.0 * u * t * t) + b * (t * t * t)
        })
        .collect()
}

/// Dirección con la que el enlace llega a una letra.
fn arrival(entry: Entry, a: P, b: P, body: &[P]) -> P {
    match entry {
        Entry::Suave => dir_start(body),
        Entry::Sobre => p(1.0, -0.04),
        Entry::Encima => unit(p(1.0, -0.75)),
        _ => unit(unit(b - a) * 0.5 + p(0.0, 0.5)),
    }
}

/// Opciones de escritura.
#[derive(Clone, Debug)]
pub struct Opts {
    /// Altura de x en mm.
    pub x_mm: f64,
    pub seed: u64,
    /// Multiplica la variación natural de la mano (0 = letra de molde exacta).
    pub pulse: f64,
    /// Distancia entre líneas, en alturas de x.
    pub line_gap: f64,
    /// Ancho máximo de línea en mm (0 = sin ajuste).
    pub wrap_mm: f64,
    /// Sustituye la probabilidad de enlace de la mano.
    pub join: Option<f64>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { x_mm: 4.0, seed: 1, pulse: 1.0, line_gap: 3.6, wrap_mm: 0.0, join: None }
    }
}

/// Opciones de una sola línea (ver [`Hand::line`]).
#[derive(Clone, Copy, Debug)]
pub struct LineOpts {
    /// Multiplica la variación natural de la mano.
    pub pulse: f64,
    /// Sustituye la probabilidad de enlace de la mano (0 = letras sueltas).
    pub join: Option<f64>,
    /// Espacio adicional en cada espacio (justificación), en unidades.
    pub extra_space: f64,
    /// Espacio adicional tras cada carácter, en unidades.
    pub tracking: f64,
    /// Permite que el avance de letras y palabras varíe con el pulso. Sin ello las letras
    /// conservan su forma variable pero caen en su posición nominal (texto en caja).
    pub free: bool,
}

impl Default for LineOpts {
    fn default() -> Self {
        LineOpts { pulse: 1.0, join: None, extra_space: 0.0, tracking: 0.0, free: true }
    }
}

struct Inst {
    strokes: Vec<Stroke>,
    later: Vec<Stroke>,
    entry: Entry,
    exit: Exit,
    letter: bool,
}

impl Hand {
    /// Prepara una letra concreta: variante, tildes, medidas de la mano e imperfecciones.
    fn instance(&self, c: char, rng: &mut Rng, last: &mut HashMap<char, usize>, j: f64, pen: f64, lift: f64) -> Option<(Inst, f64)> {
        let (vars, accent) = self.lookup(c)?;
        let mut idx = (rng.f() * vars.len() as f64) as usize % vars.len();
        if vars.len() > 1 && last.get(&c) == Some(&idx) {
            idx = (idx + 1) % vars.len();
        }
        last.insert(c, idx);
        let g = &vars[idx];
        let mut strokes: Vec<Stroke> = g.strokes.clone();
        let mut later: Vec<Stroke> = g.later.clone();
        for s in strokes.iter_mut().chain(later.iter_mut()) {
            for q in &mut s.pts {
                q.0 = self.metric(q.0);
            }
        }
        if let Some(a) = accent {
            let base = decompose(c).0;
            if matches!(base, 'i' | 'j') {
                later.clear();
            }
            let pts: Vec<P> = strokes.iter().flat_map(|s| s.pts.iter().map(|q| q.0)).filter(|q| q.y > -0.5 && q.y < self.x + 0.5).collect();
            let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.x), hi.max(q.x)));
            let cx = if lo.is_finite() { (lo + hi) / 2.0 } else { g.adv * self.width_k / 2.0 };
            let top = if base.is_uppercase() { self.cap + 1.8 } else { self.x + 2.4 };
            later.extend(accent_strokes(a, cx, top));
        }
        let adv = g.adv * self.width_k + self.tracking;
        let (size, wide, rot, own_lift) = if j > 0.0 {
            (1.0 + rng.gauss() * 0.03 * j, 1.0 + rng.gauss() * 0.035 * j, rng.gauss() * 0.02 * j, rng.gauss() * 0.18 * j)
        } else {
            (1.0, 1.0, 0.0, 0.0)
        };
        let center = p(adv / 2.0, self.x / 2.0);
        let noise = 0.09 * j;
        for s in strokes.iter_mut().chain(later.iter_mut()) {
            for q in &mut s.pts {
                let d = q.0 - center;
                let d = p(d.x * size * wide, d.y * size).rotate(rot);
                let n = if noise > 0.0 { p(rng.gauss() * noise, rng.gauss() * noise) } else { p(0.0, 0.0) };
                q.0 = center + d + n + p(pen, lift + own_lift);
            }
        }
        Some((Inst { strokes, later, entry: g.entry, exit: g.exit, letter: c.is_alphabetic() }, adv))
    }

    /// Une las letras de una palabra en trazos: primero los enlazados, luego los diferidos.
    fn assemble(&self, insts: &[Inst], rng: &mut Rng, join_k: f64) -> Vec<Polyline> {
        let n = insts.len();
        let mut joins = vec![false; n.saturating_sub(1)];
        for i in 0..n.saturating_sub(1) {
            let (a, b) = (&insts[i], &insts[i + 1]);
            if a.letter && b.letter && a.exit != Exit::No && b.entry != Entry::No {
                let pr = if a.exit == Exit::Alta { self.join_high } else { self.join } * join_k;
                joins[i] = rng.f() < pr;
            }
        }
        let mut out: Vec<Polyline> = Vec::new();
        let mut later: Vec<Polyline> = Vec::new();
        let mut open: Option<Polyline> = None;
        for (i, inst) in insts.iter().enumerate() {
            let joined_in = i > 0 && joins[i - 1];
            let joined_out = i + 1 < n && joins[i];
            let k = inst.strokes.len();
            for (si, s) in inst.strokes.iter().enumerate() {
                let last = si + 1 == k;
                let keep_tail = !last || joined_out || self.tails;
                let pts = match (s.tail, keep_tail) {
                    (Some(t), false) if t >= 2 => &s.pts[..t],
                    _ => &s.pts[..],
                };
                let mut l = render(pts);
                if si == 0 {
                    match (joined_in, open.take()) {
                        (true, Some(mut prev)) => {
                            let (a, b) = (prev[prev.len() - 1], l[0]);
                            let tb = arrival(inst.entry, a, b, &l);
                            let ta = dir_end(&prev);
                            if inst.entry == Entry::Encima {
                                // Paso por encima del arco de la letra, junto a su lado izquierdo.
                                let left = l.iter().filter(|q| q.y > self.x * 0.8).map(|q| q.x).fold(b.x, f64::min);
                                let top = l.iter().map(|q| q.y).fold(b.y, f64::max);
                                let w = p(left - 0.2, top + 0.7);
                                prev.extend(bridge(a, ta, w, p(1.0, 0.0)));
                                prev.push(w);
                                prev.extend(bridge(w, p(1.0, 0.0), b, tb));
                            } else {
                                prev.extend(bridge(a, ta, b, tb));
                            }
                            prev.extend(l);
                            l = prev;
                        }
                        (_, prev) => {
                            out.extend(prev);
                            let b = l[0];
                            let high = b.y > self.x * 1.2;
                            if i == 0 && inst.letter && self.lead_in > 0.0 && matches!(inst.entry, Entry::Pico | Entry::Suave) && (self.lead_in_high || !high) {
                                let rise = (b.y * 0.6).clamp(2.0, 6.5) * self.lead_in;
                                let a = b + p(-rise * 0.45, -rise);
                                let tb = arrival(inst.entry, a, b, &l);
                                let mut lead = vec![a];
                                lead.extend(bridge(a, unit(p(0.55, 1.0)), b, tb));
                                lead.extend(l);
                                l = lead;
                            }
                        }
                    }
                }
                if last {
                    open = Some(l);
                } else {
                    out.push(l);
                }
            }
            if k == 0 {
                out.extend(open.take());
            }
            later.extend(inst.later.iter().map(|s| render(&s.pts)));
        }
        out.extend(open);
        out.extend(later);
        out
    }

    /// Escribe una línea ya compuesta. Devuelve los trazos en unidades de la rejilla, con y
    /// hacia arriba, la línea base en 0 y el comienzo en x = 0. El avance nominal coincide
    /// con la suma de `adv` más `tracking` por carácter y `extra_space` por espacio, de modo
    /// que quien compone (ajuste, alineación, justificación) puede medir antes de escribir.
    pub fn line(&self, text: &str, rng: &mut Rng, o: &LineOpts) -> Vec<Polyline> {
        let j = (self.jitter * o.pulse).max(0.0);
        let join_k = o.join.map(|v| v / self.join.max(1e-6)).unwrap_or(1.0);
        let vary = |rng: &mut Rng, k: f64| if j > 0.0 && o.free { 1.0 + rng.gauss() * k * j } else { 1.0 };
        let mut last: HashMap<char, usize> = HashMap::new();
        let (phase, wave, tilt) = (rng.f() * std::f64::consts::TAU, 7.0 + rng.f() * 5.0, rng.gauss() * 0.004 * j);
        let mut pen = 0.0f64;
        let mut out = Vec::new();
        for (wi, word) in text.split(' ').enumerate() {
            if wi > 0 {
                pen += self.space * vary(rng, 0.12) + o.extra_space + o.tracking;
            }
            if word.is_empty() {
                continue;
            }
            let word_lift = rng.gauss() * 0.25 * j;
            let slant = (self.slant_deg + rng.gauss() * 1.6 * j).to_radians().tan();
            let mut insts = Vec::new();
            for c in word.chars() {
                let lift = word_lift + (pen / wave * std::f64::consts::TAU + phase).sin() * 0.3 * j + pen * tilt;
                match self.instance(c, rng, &mut last, j, pen, lift) {
                    Some((inst, adv)) => {
                        insts.push(inst);
                        pen += adv * vary(rng, 0.025) + o.tracking;
                    }
                    None => pen += self.space * 0.6 + o.tracking,
                }
            }
            for l in self.assemble(&insts, rng, join_k) {
                out.push(l.into_iter().map(|q| p(q.x + q.y * slant, q.y)).collect());
            }
        }
        out
    }

    /// Reparte un párrafo en líneas que no pasen de `wrap` unidades.
    fn wrap(&self, para: &str, wrap: f64) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        let mut pen = 0.0f64;
        for word in para.split(' ') {
            let width: f64 = word.chars().map(|c| self.adv(c)).sum();
            if pen > 0.0 && pen + width > wrap {
                lines.push(std::mem::take(&mut line).trim_end().to_string());
                pen = 0.0;
            }
            line.push_str(word);
            line.push(' ');
            pen += width + self.space;
        }
        lines.push(line.trim_end().to_string());
        lines
    }

    /// Escribe `text` y devuelve los trazos en mm, con y hacia abajo y el origen en la
    /// esquina superior izquierda (la primera línea base queda a 2 alturas de x).
    pub fn write(&self, text: &str, o: &Opts) -> Vec<Polyline> {
        let scale = o.x_mm / self.x;
        let wrap = if o.wrap_mm > 0.0 { o.wrap_mm / scale } else { f64::INFINITY };
        let lo = LineOpts { pulse: o.pulse, join: o.join, ..Default::default() };
        let mut rng = Rng::new(o.seed);
        let mut out = Vec::new();
        let mut row = 0usize;
        for para in text.split('\n') {
            for line in self.wrap(para, wrap) {
                let baseline = (2.0 + row as f64 * o.line_gap) * o.x_mm;
                for l in self.line(&line, &mut rng, &lo) {
                    out.push(l.into_iter().map(|q| p(q.x * scale, baseline - q.y * scale)).collect());
                }
                row += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_hands_parse_and_cover_the_alphabet() {
        for (id, _) in SOURCES {
            let h = builtin(id).unwrap_or_else(|e| panic!("{id}: {e}"));
            for c in ('a'..='z').chain('A'..='Z').chain('0'..='9') {
                assert!(h.glyphs.contains_key(&c), "{id}: falta «{c}»");
            }
            for c in "áéíóúüñÁÉÍÓÚÜÑÇç¿?¡!.,;:-'\"()«»/€&".chars() {
                assert!(h.lookup(c).is_some(), "{id}: falta «{c}»");
            }
        }
    }

    #[test]
    fn classic_hand_writes_each_word_in_one_stroke() {
        let h = builtin("clasica").unwrap();
        let o = Opts { pulse: 0.0, ..Default::default() };
        // Sin letras con trazos diferidos, una palabra es un único trazo.
        assert_eq!(h.write("hamburguesa", &o).len(), 1);
        // «minimum»: un trazo y los dos puntos de las íes.
        assert_eq!(h.write("minimum", &o).len(), 3);
    }

    #[test]
    fn pulso_has_its_own_capitals_and_digits() {
        let pulso = builtin("pulso").unwrap();
        let clasica = builtin("clasica").unwrap();
        for c in ('A'..='Z').chain('0'..='9') {
            assert_ne!(pulso.glyphs[&c][0].strokes[0].pts, clasica.glyphs[&c][0].strokes[0].pts, "{c}");
        }
    }

    #[test]
    fn pulso_joins_high_exits_and_keeps_the_pause_before_a() {
        let h = builtin("pulso").unwrap();
        let joined = Opts { pulse: 0.0, join: Some(1.0), ..Default::default() };
        let loose = Opts { join: Some(0.0), ..joined.clone() };
        for pair in ["or", "br", "ve", "ll"] {
            assert_eq!(h.write(pair, &joined).len(), 1, "{pair}");
            assert_eq!(h.write(pair, &loose).len(), 2, "{pair}");
        }
        // Un cuerpo para «tint», otro para «a», dos travesaños y el punto de la i.
        assert_eq!(h.write("tinta", &joined).len(), 5);
    }

    #[test]
    fn writing_is_deterministic() {
        let h = builtin("moderna").unwrap();
        let o = Opts::default();
        assert_eq!(h.write("la cigüeña", &o), h.write("la cigüeña", &o));
    }
}
