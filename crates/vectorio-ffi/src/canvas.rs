//! VCNV v1, little endian. Cada segmento se copia directamente al buffer de Metal.
//! Cabecera (40 B), segmentos (28 B c/u), cajas (24 B c/u).
//! RGBA ocupa cuatro bytes consecutivos. En flags, 1 y 2 marcan inicio y fin del trazo.

use vectorio_core::{BBox, P, Paper, Pen, Polyline};
use vectorio_engine::Session;

pub(crate) const HEADER: usize = 40;

pub fn encode(session: &Session) -> Vec<u8> {
    let plots = session.doc.items.iter()
        .filter(|item| item.visible && session.rendered.rev == session.rev)
        .filter_map(|item| session.rendered.items.get(&item.id)
            .map(|plot| (item.id, plot.parts.as_slice())));
    encode_plots(&session.doc.paper, session.rev, &session.doc.pens, plots)
}

pub fn encode_plots<'a>(
    paper: &Paper,
    revision: u64,
    pens: &[Pen],
    plots: impl IntoIterator<Item = (u64, &'a [(usize, Vec<Polyline>)])>,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(b"VCNV");
    bytes.extend(1u16.to_le_bytes());
    bytes.extend((HEADER as u16).to_le_bytes());
    bytes.extend(revision.to_le_bytes());
    for x in [paper.width_mm, paper.height_mm, paper.margin_mm] {
        push_float(&mut bytes, x);
    }
    bytes.resize(HEADER, 0);
    let mut boxes = Vec::new();
    let mut segments: u32 = 0;
    for (id, parts) in plots {
        let mut bbox = BBox::empty();
        for (ink, paths) in parts {
            let Some(pen) = pens.get(*ink) else {
                continue;
            };
            let width = pen.width_mm as f32;
            if !width.is_finite() || width <= 0.0 {
                continue;
            }
            for path in paths {
                for (i, pair) in path.windows(2).enumerate() {
                    let [a, b] = [pair[0], pair[1]];
                    if ![a.x, a.y, b.x, b.y].iter().all(|v| (*v as f32).is_finite()) {
                        continue;
                    }
                    if segments == u32::MAX {
                        break;
                    }
                    segments += 1;
                    for p in [a, b] {
                        push_point(&mut bytes, p);
                        bbox.add(p);
                    }
                    bytes.extend(width.to_le_bytes());
                    bytes.extend([pen.color[0], pen.color[1], pen.color[2], 255]);
                    let flags = u32::from(i == 0) | (u32::from(i + 2 == path.len()) << 1);
                    bytes.extend(flags.to_le_bytes());
                }
            }
        }
        if !bbox.is_empty() {
            boxes.push((id, bbox));
        }
    }
    bytes[28..32].copy_from_slice(&segments.to_le_bytes());
    bytes[32..36].copy_from_slice(&(boxes.len() as u32).to_le_bytes());
    for (id, bbox) in boxes {
        bytes.extend(id.to_le_bytes());
        push_point(&mut bytes, bbox.min);
        push_point(&mut bytes, bbox.max);
    }
    bytes
}

fn push_point(bytes: &mut Vec<u8>, p: P) {
    push_float(bytes, p.x);
    push_float(bytes, p.y);
}

fn push_float(bytes: &mut Vec<u8>, value: f64) {
    bytes.extend((value as f32).to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{mpsc, Arc},
        time::Duration,
    };
    use vectorio_core::{p, Document, Geometry, Item};

    #[test]
    fn encodes_paper_ink_segments_and_object_bounds_in_canvas_order() {
        let (ready, receive) = mpsc::channel();
        let mut session = Session::new(
            Document::default(),
            Arc::new(move || {
                let _ = ready.send(());
            }),
        );
        let geometry = Geometry::Path {
            closed: false,
            lines: vec![vec![p(4.0, 5.0), p(6.0, 7.0)]],
        };
        let id = session.add_item(Item::new("Trazo", geometry.clone(), p(0.0, 0.0)));
        let mut hidden = Item::new("Oculto", geometry, p(50.0, 60.0));
        hidden.visible = false;
        session.add_item(hidden);
        session.track_changes(false);
        receive.recv_timeout(Duration::from_secs(5)).unwrap();
        session.track_changes(false);
        let b = encode(&session);
        assert_eq!(&b[..4], b"VCNV");
        assert_eq!(b.len(), HEADER + 28 + 24);
        assert_eq!(u32::from_le_bytes(b[28..32].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(b[32..36].try_into().unwrap()), 1);
        assert_eq!(f32::from_le_bytes(b[40..44].try_into().unwrap()), 4.0);
        let [r, g, b_channel] = session.doc.pens[0].color;
        assert_eq!(&b[60..64], &[r, g, b_channel, 255]);
        assert_eq!(b[64], 3);
        assert_eq!(u64::from_le_bytes(b[68..76].try_into().unwrap()), id);
        assert_eq!(f32::from_le_bytes(b[88..92].try_into().unwrap()), 7.0);
    }
}
