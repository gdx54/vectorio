//! Recupera la receta editable y su informe sin mutar el documento.
use vectorio_core::{
    volumetric::{MeshReport, Recipe},
    Document,
};

pub struct EditableVolume {
    pub name: String,
    pub recipe: Recipe,
    pub report: MeshReport,
}

pub fn reopen(doc: &Document, group: u64) -> Option<EditableVolume> {
    let name = doc.volume(group)?.name.clone();
    let recipe = doc.volume_recipe(group)?;
    let report = recipe
        .mesh
        .clone()
        .validated()
        .map(|(_, report)| report)
        .unwrap_or_default();
    Some(EditableVolume {
        name,
        recipe,
        report,
    })
}
