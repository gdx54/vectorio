//! Catálogo de generadores y variantes de escena.
use crate::create_worker::CreatePrefs;
use vectorio_core::generate::{self, ParamSpec, ParamValue, Params};

pub struct Choice {
    pub generator: &'static str,
    pub variant: Option<(&'static str, &'static str)>,
    pub label: String,
    pub category: String,
}

pub fn variant_parameter(generator: &str) -> Option<&'static str> {
    match generator {
        "domes" => Some("world"),
        "harbour" => Some("port"),
        "megastructure" => Some("structure"),
        "festival_city" => Some("event"),
        "spiro" => Some("kind"),
        _ => None,
    }
}

impl Choice {
    pub fn key(&self) -> String {
        self.variant.map_or_else(
            || self.generator.into(),
            |(id, value)| format!("{}/{id}/{value}", self.generator),
        )
    }
    pub fn params(&self) -> Params {
        let mut params = Params::default();
        if let Some((id, value)) = self.variant {
            params.set(id, ParamValue::Text(value.into()));
        }
        params
    }
    pub fn matches(&self, settings: &CreatePrefs) -> bool {
        if self.generator != settings.generator {
            return false;
        }
        self.variant.is_none_or(|(id, value)| {
            let generator = generate::find(self.generator).unwrap();
            settings
                .params
                .get(self.generator)
                .cloned()
                .unwrap_or_default()
                .normalized(&generator.params())
                .choice(id)
                == value
        })
    }
}

pub fn choices_with(translate: impl Fn(&str) -> String) -> Vec<Choice> {
    let mut choices = vec![];
    for generator in generate::all() {
        let category = translate(match generator.id() {
            "white_village" | "blocks" | "megastructure" => tm!("Arquitectura"),
            "festival_city" => tm!("Ciudades"),
            "harbour" => tm!("Puertos"),
            "domes" => tm!("Mundos"),
            _ => generator.category(),
        });
        let variant = variant_parameter(generator.id()).and_then(|id| {
            generator.params().into_iter().find_map(|spec| match spec {
                ParamSpec::Choice {
                    id: parameter,
                    options,
                    ..
                } if id == parameter => Some((id, options)),
                _ => None,
            })
        });
        if let Some((id, options)) = variant {
            for (value, label) in options {
                choices.push(Choice {
                    generator: generator.id(),
                    variant: Some((id, *value)),
                    label: format!(
                        "{} · {}",
                        translate(generator.name()),
                        translate(label)
                    ),
                    category: category.clone(),
                });
            }
        } else {
            choices.push(Choice {
                generator: generator.id(),
                variant: None,
                label: translate(generator.name()),
                category,
            });
        }
    }
    // Agrupa categorías sin depender del orden de registro de los generadores.
    let mut order = Vec::new();
    for choice in &choices {
        if !order.contains(&choice.category) {
            order.push(choice.category.clone());
        }
    }
    choices.sort_by_key(|choice| order.iter().position(|c| c == &choice.category).unwrap());
    choices
}

pub fn choices() -> Vec<Choice> {
    choices_with(str::to_owned)
}
