//! Estado de aplicación y cálculos en segundo plano de Vectorio.

use std::sync::Arc;

/// Avisa al consumidor cuando puede recoger un resultado. Se llama desde el worker.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

macro_rules! tm {
    ($s:literal) => {
        $s
    };
}

pub mod create_catalog;
pub mod create_worker;
pub mod files;
pub mod fmt;
pub mod machine_session;
pub mod output_worker;
pub mod palettes;
pub mod paths;
pub mod photo_worker;
pub mod prefs;
pub mod recovery;
pub mod session;
pub mod strokes;
pub mod styles;
pub mod volumetric_continuity;
pub mod volumetric_finishing;
pub mod volumetric_reading;
pub mod volumetric_stats;
pub mod volumetric_styles;
pub mod volumetric_worker;

pub use session::Session;
