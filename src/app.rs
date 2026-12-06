use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::config::{self, Rule};
use crate::lang::{self, Strings};

pub struct State {
    pub config: PathBuf,
    pub exe: PathBuf,
    pub rules: Vec<Rule>,
    pub selected_language: &'static str,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub matched: usize,
    pub hdr: bool,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
const POISON_WARNING: &str = "application state was poisoned and recovered";

pub fn init(state: State) {
    STATE
        .set(Mutex::new(state))
        .unwrap_or_else(|_| panic!("application state must be initialized exactly once"));
}

pub fn get() -> MutexGuard<'static, State> {
    let state = STATE
        .get()
        .expect("application state is initialised before any thread touches it");
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            guard.warn(POISON_WARNING);
            guard
        }
    }
}

impl State {
    pub fn reload(&mut self) {
        match config::load(&self.config) {
            Ok(loaded) => {
                self.rules = loaded.rules;
                self.warnings = loaded.warnings;
                let choice = lang::setting(loaded.language.as_deref());
                self.selected_language = choice.code;
                if let Some(warning) = choice.warning {
                    self.warnings.push(warning);
                }
            }
            Err(err) => self.warnings = vec![err],
        }
    }

    pub fn set_language(&mut self, code: &'static str) {
        self.selected_language = code;
        self.persist();
    }

    pub fn actual_language(&self) -> &'static Strings {
        lang::resolve_language(self.selected_language)
    }

    pub fn persist(&mut self) {
        if let Err(err) = config::save(&self.config, self.selected_language, &self.rules) {
            self.warn(err);
        }
    }

    pub fn warn(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }
}
