use std::collections::BTreeSet;

use vectorio_core::{
    generate::{
        self, Detail, GenContext, GenOutput, GeneratedGroup, InkChoice, ParamSpec, ParamValue,
        Params,
    },
    geom::Rng,
    Document, Paper, Pen,
};
use vectorio_engine::{create_catalog, create_worker, session::Tool};

use crate::{
    canvas, operation,
    workshops::{printable_area, DraftResult, WorkshopOption},
    EngineError, VectorioEngine,
};

#[derive(Clone, uniffi::Record)]
pub struct SceneChoice {
    pub id: String,
    pub name: String,
    pub category: String,
}

#[derive(Clone, uniffi::Enum)]
pub enum SceneValue {
    Number { value: f64 },
    Text { value: String },
    Toggle { value: bool },
}

#[derive(Clone, uniffi::Record)]
pub struct SceneParameter {
    pub id: String,
    pub label: String,
    pub section: String,
    pub hint: Option<String>,
    pub value: SceneValue,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub options: Vec<WorkshopOption>,
}

#[derive(Clone, uniffi::Record)]
pub struct SceneSettings {
    pub values: std::collections::HashMap<String, SceneValue>,
    pub locks: Vec<String>,
    pub seed: u64,
    pub palette: String,
    pub ink_count: u32,
}

#[derive(uniffi::Record)]
pub struct SceneControls {
    pub settings: SceneSettings,
    pub parameters: Vec<SceneParameter>,
    pub palettes: Vec<WorkshopOption>,
    pub inks: Vec<crate::InkInfo>,
    pub max_inks: u32,
    pub has_volume: bool,
}

#[derive(uniffi::Record)]
pub struct SceneVolumeSource {
    pub generator: String,
    pub parameters_json: String,
    pub seed: u64,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub pen_mm: f64,
    pub palette: String,
    pub ink_count: u32,
}

pub(crate) struct SceneDraft {
    paper: Paper,
    pens: Vec<Pen>,
    group: GeneratedGroup,
    final_output: Option<GenOutput>,
    preview: Option<DraftResult>,
}

fn choice(id: &str) -> Result<create_catalog::Choice, EngineError> {
    create_catalog::choices()
        .into_iter()
        .find(|entry| entry.key() == id)
        .ok_or_else(|| operation("No se encuentra la escena."))
}

fn settings(
    entry: &create_catalog::Choice,
    input: Option<SceneSettings>,
    randomize: bool,
) -> (SceneSettings, Params, Option<InkChoice>) {
    let generator = generate::find(entry.generator).unwrap();
    let specs = generator.params();
    let plan = generator.inks();
    let default = plan.default_choice();
    let mut input = input.unwrap_or_else(|| SceneSettings {
        values: Default::default(),
        locks: vec![],
        seed: 0,
        palette: default.palette,
        ink_count: default.count as u32,
    });
    let mut params = entry.params();
    for (id, value) in input.values {
        let value = match value {
            SceneValue::Number { value } => ParamValue::Number(value),
            SceneValue::Text { value } => ParamValue::Text(value),
            SceneValue::Toggle { value } => ParamValue::Bool(value),
        };
        params.set(&id, value);
    }
    params = params.normalized(&specs);
    if randomize {
        let mut rng = Rng::new(input.seed);
        input.seed = rng.next_u64();
        generator.randomize(
            &mut rng,
            &mut params,
            &BTreeSet::from_iter(input.locks.iter().cloned()),
        );
    }
    input.values = params
        .0
        .iter()
        .map(|(key, value)| {
            let value = match value {
                ParamValue::Number(value) => SceneValue::Number { value: *value },
                ParamValue::Text(value) => SceneValue::Text {
                    value: value.clone(),
                },
                ParamValue::Bool(value) => SceneValue::Toggle { value: *value },
            };
            (key.clone(), value)
        })
        .collect();
    let inks = (!input.palette.is_empty()).then(|| {
        plan.normalized(&InkChoice {
            palette: input.palette.clone(),
            count: input.ink_count as usize,
        })
    });
    if let Some(inks) = &inks {
        input.palette = inks.palette.clone();
        input.ink_count = inks.count as u32;
    }
    (input, params, inks)
}

fn encode(document: &Document, revision: u64) -> Vec<u8> {
    let plots: Vec<_> = document
        .items
        .iter()
        .map(|item| (item.id, item.plot(&document.pens)))
        .collect();
    canvas::encode_plots(
        &document.paper,
        revision,
        &document.pens,
        plots.iter().map(|(id, p)| (*id, p.as_slice())),
    )
}

fn place(document: &mut Document, group: GeneratedGroup, output: GenOutput) -> Vec<u64> {
    match &group.ink_choice {
        Some(choice) => {
            let plan = generate::find(&group.generator).unwrap().inks();
            let pens = plan.assign(choice, output.parts.iter().map(|part| part.name.as_str()));
            document.put_generated_with_inks(group, output, None, &pens)
        }
        None => document.put_generated(group, output, None),
    }
}

#[uniffi::export]
impl VectorioEngine {
    pub fn scene_catalog(&self) -> Vec<SceneChoice> {
        create_catalog::choices()
            .into_iter()
            .map(|entry| SceneChoice {
                id: entry.key(),
                name: entry.label,
                category: entry.category,
            })
            .collect()
    }

    pub fn scene_thumbnail(&self, id: String) -> Result<Option<Vec<u8>>, EngineError> {
        let entry = choice(&id)?;
        let mut state = self.state.lock().unwrap();
        let workshops = &mut state.workshops;
        workshops.thumbnails.poll();
        if let Some(output) = workshops.thumbnails.outputs.get(&id) {
            let paper = Paper {
                width_mm: 100.0,
                height_mm: 70.0,
                margin_mm: 3.0,
                ..Paper::default()
            };
            let mut doc = Document {
                paper: paper.clone(),
                ..Document::default()
            };
            let (settings, params, inks) = settings(&entry, None, false);
            let mut group = GeneratedGroup::new(
                entry.label,
                entry.generator.into(),
                params,
                settings.seed,
                printable_area(&paper),
            );
            group.ink_choice = inks;
            place(&mut doc, group, output.clone());
            return Ok(Some(encode(&doc, 0)));
        }
        workshops.thumbnails.request(workshops.wake.clone(), &entry);
        Ok(None)
    }

    pub fn scene_controls(
        &self,
        id: String,
        input: Option<SceneSettings>,
        randomize: bool,
    ) -> Result<SceneControls, EngineError> {
        let entry = choice(&id)?;
        let generator = generate::find(entry.generator).unwrap();
        let (settings, params, inks) = settings(&entry, input, randomize);
        let plan = generator.inks();
        let mut section = String::new();
        let mut parameters = vec![];
        for spec in generator.params() {
            if let ParamSpec::Section { label } = spec {
                section = label.into();
            }
            let Some(id) = spec.id().filter(|_| spec.shown(&params)) else {
                continue;
            };
            let Some(value) = settings.values.get(id).cloned() else {
                continue;
            };
            let (min, max, step, options) = match &spec {
                ParamSpec::Range { min, max, step, .. } => (*min, *max, *step, vec![]),
                ParamSpec::Choice { options, .. } => (
                    0.0,
                    0.0,
                    0.0,
                    options
                        .iter()
                        .map(|(id, label)| WorkshopOption {
                            id: (*id).into(),
                            label: (*label).into(),
                        })
                        .collect(),
                ),
                _ => (0.0, 0.0, 0.0, vec![]),
            };
            parameters.push(SceneParameter {
                id: id.into(),
                label: spec.label().into(),
                section: section.clone(),
                hint: spec.hint().map(str::to_owned),
                value,
                min,
                max,
                step,
                options,
            });
        }
        let max_inks = plan
            .palette(&settings.palette)
            .map_or(0, |p| p.inks.len() as u32);
        let inks = inks.as_ref().map_or_else(Vec::new, |choice| {
            plan.active(choice)
                .iter()
                .map(|ink| crate::InkInfo {
                    name: ink.name.into(),
                    custom_name: true,
                    width_mm: ink.width_mm,
                    rgba: u32::from_le_bytes([ink.color[0], ink.color[1], ink.color[2], 255]),
                })
                .collect()
        });
        Ok(SceneControls {
            settings,
            parameters,
            max_inks,
            inks,
            has_volume: generator.has_volume(),
            palettes: plan
                .palettes
                .iter()
                .map(|palette| WorkshopOption {
                    id: palette.id.into(),
                    label: palette.name.into(),
                })
                .collect(),
        })
    }

    pub fn request_scene(
        &self,
        id: String,
        input: SceneSettings,
        final_detail: bool,
    ) -> Result<u64, EngineError> {
        let entry = choice(&id)?;
        let (_, params, inks) = settings(&entry, Some(input.clone()), false);
        let generator = generate::find(entry.generator).unwrap();
        let mut state = self.state.lock().unwrap();
        let paper = state.session.doc.paper.clone();
        let pens = state.session.doc.pens.clone();
        let pen_mm = match &inks {
            Some(inks) => generator.inks().ink_for(inks, 0, "trama").width_mm,
            None => pens
                .get(state.session.active_pen)
                .map_or(0.4, |pen| pen.width_mm),
        };
        let area = printable_area(&paper);
        let request = create_worker::Request {
            generator: entry.generator.into(),
            params: params.clone(),
            context: GenContext {
                area,
                seed: input.seed,
                pen_mm,
                detail: if final_detail {
                    Detail::Final
                } else {
                    Detail::Preview
                },
            },
        };
        let mut group = GeneratedGroup::new(
            entry.label,
            request.generator.clone(),
            params,
            input.seed,
            area,
        );
        group.ink_choice = inks;
        state.workshops.scene_ready = None;
        Ok(state.workshops.scene.submit(move |ticket| {
            let output = create_worker::calculate(&request)?;
            ticket.check()?;
            let can_place = output
                .parts
                .iter()
                .any(|part| part.lines.iter().any(|line| line.len() > 1));
            let message = output
                .warning
                .clone()
                .or_else(|| (!can_place).then(|| "La escena no contiene trazos.".into()));
            let (canvas, final_output) = if final_detail {
                (vec![], can_place.then_some(output))
            } else {
                let mut doc = Document {
                    paper: paper.clone(),
                    pens: pens.clone(),
                    ..Document::default()
                };
                place(&mut doc, group.clone(), output);
                (encode(&doc, 0), None)
            };
            Ok(SceneDraft {
                paper,
                pens,
                group,
                final_output,
                preview: Some(DraftResult {
                    canvas,
                    message,
                    can_place,
                }),
            })
        }))
    }

    pub fn poll_scene(&self, request: u64) -> Result<Option<DraftResult>, EngineError> {
        let mut state = self.state.lock().unwrap();
        let Some(reply) = state.workshops.scene.take(request) else {
            return Ok(None);
        };
        let mut draft = reply.map_err(operation)?;
        let preview = draft.preview.take();
        if draft.final_output.is_some() {
            state.workshops.scene_ready = Some((request, draft));
        }
        Ok(preview)
    }

    pub fn cancel_scene(&self, request: u64) {
        let mut state = self.state.lock().unwrap();
        if state.workshops.scene.is_current(request) {
            state.workshops.scene.cancel();
            state.workshops.scene_ready = None;
        }
    }

    pub fn place_scene(&self, request: u64) -> Result<(), EngineError> {
        let mut state = self.state.lock().unwrap();
        let (_, draft) = state
            .workshops
            .scene_ready
            .take()
            .filter(|(id, _)| *id == request)
            .ok_or_else(|| operation("La escena todavía no está lista."))?;
        let session = &mut state.session;
        if session.doc.paper != draft.paper || session.doc.pens != draft.pens {
            return Err(operation(
                "El papel o las tintas cambiaron. Vuelve a calcular la escena.",
            ));
        }
        let ids = place(&mut session.doc, draft.group, draft.final_output.unwrap());
        session.choose_tool(Tool::Select);
        session.set_selection(ids);
        Ok(())
    }

    pub fn scene_volume_source(
        &self,
        id: String,
        input: SceneSettings,
    ) -> Result<SceneVolumeSource, EngineError> {
        let entry = choice(&id)?;
        let generator = generate::find(entry.generator).unwrap();
        if !generator.has_volume() {
            return Err(operation("Esta escena no contiene un modelo 3D."));
        }
        let (settings, params, inks) = settings(&entry, Some(input), false);
        let state = self.state.lock().unwrap();
        let area = printable_area(&state.session.doc.paper);
        let pen_mm = match inks {
            Some(inks) => generator.inks().ink_for(&inks, 0, "trama").width_mm,
            None => state
                .session
                .doc
                .pens
                .get(state.session.active_pen)
                .map_or(0.4, |pen| pen.width_mm),
        };
        Ok(SceneVolumeSource {
            generator: entry.generator.into(),
            parameters_json: serde_json::to_string(&params).map_err(operation)?,
            seed: settings.seed,
            min_x: area.min.x,
            min_y: area.min.y,
            max_x: area.max.x,
            max_y: area.max.y,
            pen_mm,
            palette: settings.palette,
            ink_count: settings.ink_count,
        })
    }
}
