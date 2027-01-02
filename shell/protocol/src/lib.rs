//! The protocol of Enji's shell, which assembles the modules: the core
//! (`enji`), always running, and For You, Charts and Search, which can be
//! switched off.

#[bern::protocol(namespace = "shell", version = 1)]
pub mod shell {
    use bern::prelude::*;

    #[state]
    pub struct State {
        /// Kept until the main window consumes the request, even if it was closed.
        pub settings_requested: bool,
    }

    #[commands]
    pub trait Commands {
        /// Bring the main window forward and navigate to its Settings page.
        fn open_settings(&mut self) -> Result<(), CommandError>;
        fn settings_opened(&mut self) -> Result<(), CommandError>;

        /// Switch an optional module on or off: `recommend` (For You),
        /// `charts` or `search`.
        fn set_module(&mut self, id: String, on: bool) -> Result<(), CommandError>;
    }
}
