use vectorio_core::{
    machine::{remote, MachineSettings},
    Paper,
};
use vectorio_engine::prefs::{Language, NewDocument};

use crate::{operation, output::OutputOptions, volume::VolumePaper, EngineError, VectorioEngine};

#[derive(Clone, uniffi::Record)]
pub struct NativeMachineSettings {
    pub wifi: bool,
    pub host: String,
    pub port: u16,
    pub steps_per_mm: f64,
    pub travel_x: f64,
    pub travel_y: f64,
    pub origin_x: f64,
    pub origin_y: f64,
    pub pen_up: f64,
    pub pen_down: f64,
    pub acceleration: f64,
    pub travel_acceleration: f64,
    pub junction: f64,
    pub maximum_speed: f64,
    pub return_home: bool,
    pub release: bool,
    pub disconnect: bool,
    pub break_minutes: u32,
}

impl NativeMachineSettings {
    fn read(value: &MachineSettings, port: u16) -> Self {
        Self {
            wifi: value.wifi,
            host: value.wifi_host.clone(),
            port,
            steps_per_mm: value.steps_per_mm,
            travel_x: value.travel_mm[0],
            travel_y: value.travel_mm[1],
            origin_x: value.paper_origin_mm[0],
            origin_y: value.paper_origin_mm[1],
            pen_up: value.pen_up_pct,
            pen_down: value.pen_down_pct,
            acceleration: value.accel,
            travel_acceleration: value.travel_accel,
            junction: value.junction_mm,
            maximum_speed: value.max_speed,
            return_home: value.return_home,
            release: value.release_when_done,
            disconnect: value.disconnect_when_done,
            break_minutes: value.break_minutes,
        }
    }

    fn validated(self) -> Result<(MachineSettings, u16), EngineError> {
        let settings = MachineSettings {
            wifi: self.wifi,
            wifi_host: self.host.trim().into(),
            steps_per_mm: self.steps_per_mm,
            travel_mm: [self.travel_x, self.travel_y],
            paper_origin_mm: [self.origin_x, self.origin_y],
            pen_up_pct: self.pen_up,
            pen_down_pct: self.pen_down,
            accel: self.acceleration,
            travel_accel: self.travel_acceleration,
            junction_mm: self.junction,
            max_speed: self.maximum_speed,
            return_home: self.return_home,
            release_when_done: self.release,
            disconnect_when_done: self.disconnect,
            break_minutes: self.break_minutes,
        };
        if !settings.valid()
            || self.port == 0
            || (settings.wifi && !remote::valid_host(&settings.wifi_host))
        {
            return Err(operation(
                "Revisa el host, el puerto y las medidas de la máquina.",
            ));
        }
        Ok((settings, self.port))
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum NativeLanguage {
    System,
    Spanish,
    English,
}

impl From<Language> for NativeLanguage {
    fn from(language: Language) -> Self {
        match language {
            Language::System => Self::System,
            Language::Spanish => Self::Spanish,
            Language::English => Self::English,
        }
    }
}

impl From<NativeLanguage> for Language {
    fn from(language: NativeLanguage) -> Self {
        match language {
            NativeLanguage::System => Self::System,
            NativeLanguage::Spanish => Self::Spanish,
            NativeLanguage::English => Self::English,
        }
    }
}

#[derive(Clone, uniffi::Record)]
pub struct NativePreferences {
    pub language: NativeLanguage,
    pub plotter_name: String,
    pub show_tips: bool,
    pub paper: VolumePaper,
    pub output: OutputOptions,
    pub machine: NativeMachineSettings,
}

#[derive(uniffi::Enum)]
pub enum PreferencesEdit {
    Language {
        language: NativeLanguage,
    },
    General {
        plotter_name: String,
        show_tips: bool,
    },
    Paper {
        paper: VolumePaper,
    },
    Output {
        output: OutputOptions,
    },
    Machine {
        machine: NativeMachineSettings,
    },
    UseDocument,
}

impl NativePreferences {
    fn read(prefs: &vectorio_engine::prefs::Preferences) -> Self {
        Self {
            language: prefs.language.into(),
            plotter_name: prefs.plotter_name.clone(),
            show_tips: prefs.show_tips,
            paper: (&prefs.new_document.paper).into(),
            output: OutputOptions::read(&prefs.new_document.plot, &prefs.new_document.output),
            machine: NativeMachineSettings::read(&prefs.machine, prefs.wifi_port),
        }
    }
}

fn new_paper(paper: VolumePaper) -> Result<Paper, EngineError> {
    let VolumePaper {
        name,
        width,
        height,
        margin,
    } = paper;
    if !(10. ..=10_000.).contains(&width)
        || !(10. ..=10_000.).contains(&height)
        || !(0. ..=0.45 * width.min(height)).contains(&margin)
    {
        return Err(operation("Revisa las medidas del papel."));
    }
    Ok(Paper {
        name,
        width_mm: width,
        height_mm: height,
        margin_mm: margin,
    })
}

#[uniffi::export]
impl VectorioEngine {
    pub fn preferences(&self) -> NativePreferences {
        NativePreferences::read(&self.state.lock().unwrap().preferences)
    }

    pub fn edit_preferences(
        &self,
        edit: PreferencesEdit,
    ) -> Result<NativePreferences, EngineError> {
        let mut state = self.state.lock().unwrap();
        let mut prefs = state.preferences.clone();
        match edit {
            PreferencesEdit::Language { language } => prefs.language = language.into(),
            PreferencesEdit::General {
                plotter_name,
                show_tips,
            } => {
                prefs.plotter_name = plotter_name.trim().chars().take(80).collect();
                prefs.show_tips = show_tips;
            }
            PreferencesEdit::Paper { paper } => prefs.new_document.paper = new_paper(paper)?,
            PreferencesEdit::Output { output } => {
                (prefs.new_document.plot, prefs.new_document.output) = output.validated()?;
            }
            PreferencesEdit::Machine { machine } => {
                if !state.workshops.machine.can_configure() {
                    return Err(operation("Desconecta la máquina para cambiar sus ajustes."));
                }
                (prefs.machine, prefs.wifi_port) = machine.validated()?;
                state.workshops.output.cancel();
            }
            PreferencesEdit::UseDocument => {
                prefs.new_document = NewDocument::from_document(&state.session.doc)
            }
        }
        prefs.save().map_err(operation)?;
        let result = NativePreferences::read(&prefs);
        state.preferences = prefs;
        Ok(result)
    }
}
