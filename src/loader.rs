use std::{env, ffi::OsString, fmt, path::PathBuf};

use crate::{
    Config, Error, KeyPath, Origin, key_path,
    layer::{
        environment::{self, Variables},
        file,
        text::Override,
    },
    reference::{Template, resolve},
    tree::Node,
};

const RUN_MODE_KEY: &str = "run_mode";
const RUN_MODE_VARIABLE: &str = "RUN_MODE";

// The files that every run mode reads. No run mode can have one of these names.
pub const DEFAULT: &str = "default";
pub const LOCAL: &str = "local";

/// Loads a directory of TOML files, and optionally environment variables, into a [`Config`].
///
/// The crate documentation lists [the layers](crate#layers) in their order, and says where
/// [the run mode](crate#the-run-mode) comes from.
#[derive(Clone)]
#[must_use]
pub struct Loader {
    dir: PathBuf,
    env_prefix: Option<String>,
    env_vars: Vec<(String, String)>,
    variables: Option<Variables>,
    values: Vec<(String, OsString, Origin)>,
}

impl Loader {
    /// Loads from `dir`. A relative path starts at the working directory.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            env_prefix: None,
            env_vars: Vec::new(),
            variables: None,
            values: Vec::new(),
        }
    }

    /// Selects a [run mode](crate#the-run-mode), over any variable and `default.toml`.
    pub fn run_mode(self, mode: impl Into<OsString>) -> Self {
        self.set(RUN_MODE_KEY, mode, "Loader::run_mode")
    }

    /// Lets environment variables override values. With the prefix `APP`, the variable
    /// `APP_SERVER__PORT` sets `server.port`. Keys are in lower case. A prefix that already ends in
    /// an underscore gets no other one. Calling this again replaces the prefix.
    ///
    /// The type of the field decides how the text is read, as
    /// [described here](crate#environment-variables). References in it are not resolved.
    ///
    /// Variables have no order, so two that set the same value are an error.
    pub fn env_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.env_prefix = Some(prefix.into());
        self
    }

    /// Lets the environment variable called exactly `name` set the value at `key`, such as
    /// `server.port`.
    ///
    /// Several names for one key are tried in the order of the calls, and the first that is set
    /// counts, even if it is blank. [`env_prefix`](Self::env_prefix) ignores a variable that is
    /// named here.
    pub fn env_var(mut self, name: impl Into<String>, key: impl Into<String>) -> Self {
        self.env_vars.push((name.into(), key.into()));
        self
    }

    /// Sets the value at `key`, over every other layer and over earlier calls. This is how
    /// command-line flags take part.
    ///
    /// The text is read in the way a variable's is, so a list is written as a TOML array. Error
    /// messages say that it came from `source`, such as `flag --port`.
    ///
    /// A reference can use a value that only the program knows:
    ///
    /// ```
    /// # use grafton_config::Loader;
    /// // default.toml can now have `data = "${program.dir}/data"`.
    /// let dir = std::env::current_dir()?;
    /// let loader = Loader::new("config").set("program.dir", dir, "the program");
    /// # Ok::<(), std::io::Error>(())
    /// ```
    pub fn set(
        mut self,
        key: impl Into<String>,
        text: impl Into<OsString>,
        source: impl AsRef<str>,
    ) -> Self {
        let origin = Origin::Program(source.as_ref().into());
        self.values.push((key.into(), text.into(), origin));
        self
    }

    /// Uses these variables in place of the process environment, which keeps tests independent of
    /// the machine they run on. Calling this again replaces all of them.
    ///
    /// A blank variable is an empty text. Leave blank ones out here if they should count as unset:
    ///
    /// ```
    /// # use grafton_config::Loader;
    /// let variables = std::env::vars_os().filter(|(_, text)| !text.is_empty());
    /// let loader = Loader::new("config").env_prefix("APP").env(variables);
    /// ```
    pub fn env<K: Into<OsString>, V: Into<OsString>>(
        mut self,
        variables: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        self.variables = Some(
            variables
                .into_iter()
                .map(|(name, text)| (name.into(), text.into()))
                .collect(),
        );
        self
    }

    /// Reads and merges every layer, then resolves references.
    ///
    /// # Errors
    ///
    /// Returns an error if a required file is missing, a layer is malformed, or a reference cannot
    /// be resolved.
    pub fn load(&self) -> Result<Config, Error> {
        let mut overrides = self.overrides()?;

        let path = self.path(DEFAULT);
        let mut tree = file::read(&path)?.ok_or(Error::MissingDefault { path })?;
        let mode_file = select_run_mode(&tree, &overrides)?.map(|(mode, origin)| {
            let path = self.path(mode);
            file::read(&path)?.ok_or_else(|| Error::MissingRunMode {
                mode: mode.to_owned(),
                origin: origin.clone(),
                path,
            })
        });
        let mode_file = mode_file.transpose()?;
        let local_file = file::read(&self.path(LOCAL))?;

        let run_mode = run_mode_key();
        let mut dropped = Vec::new();
        for layer in mode_file.into_iter().chain(local_file) {
            if let Some(node) = layer.find(run_mode.segments()) {
                return Err(Error::MisplacedRunMode {
                    origin: node.place.origin.clone(),
                });
            }
            tree.merge(layer, &mut dropped);
        }
        // They all look at the files, so none of them sees what another one sets.
        for over in &mut overrides {
            over.imitate(&tree);
        }
        for over in &overrides {
            tree.apply(over, &mut dropped)?;
        }

        let resolved = resolve(&tree)?;
        // Overriding a derived value must not make the values it was built from look unused.
        for target in dropped.into_iter().chain([run_mode]) {
            if let (node, []) = resolved.follow(target.segments()) {
                node.read_all();
            }
        }
        Ok(Config(resolved))
    }

    fn path(&self, stem: &str) -> PathBuf {
        self.dir.join(format!("{stem}.toml"))
    }

    /// The values from variables, and after them those from the program.
    fn overrides(&self) -> Result<Vec<Override>, Error> {
        let names = self.env_vars.iter();
        let names: Result<Vec<_>, Error> = names
            .map(|(name, key)| Ok((name.clone(), KeyPath::from_program(key)?)))
            .collect();
        let mut names = names?;
        let run_mode = run_mode_key();
        if names.iter().all(|(_, key)| *key != run_mode) {
            names.push((RUN_MODE_VARIABLE.to_owned(), run_mode));
        }

        let variables = self.variables.clone();
        let variables = variables.unwrap_or_else(|| env::vars_os().collect());
        let mut overrides = environment::read(&names, self.env_prefix.as_deref(), &variables)?;
        for (key, text, origin) in &self.values {
            let key = KeyPath::from_program(key)?;
            overrides.push(Override::new(key, text, origin.clone())?);
        }
        Ok(overrides)
    }
}

fn run_mode_key() -> KeyPath {
    KeyPath::default().join(RUN_MODE_KEY)
}

/// Finds the run mode and what set it.
fn select_run_mode<'a>(
    default: &'a Node<Template>,
    overrides: &'a [Override],
) -> Result<Option<(&'a str, &'a Origin)>, Error> {
    let key = run_mode_key();
    let mut node = default.find(key.segments());
    for over in overrides {
        match over.key.segments().strip_prefix(key.segments()) {
            Some([]) => node = Some(&over.node),
            // The run mode is text, so nothing can be inside it.
            Some(_) => return Err(over.error("cannot be nested under `run_mode`")),
            None => {}
        }
    }
    let Some(node) = node else {
        return Ok(None);
    };
    let origin = &node.place.origin;
    match node.template().and_then(Template::as_literal) {
        Some(mode) if is_run_mode(mode) => Ok(Some((mode, origin))),
        _ => Err(Error::InvalidRunMode {
            origin: origin.clone(),
        }),
    }
}

fn is_run_mode(mode: &str) -> bool {
    // Some file systems ignore case.
    let is_taken = [DEFAULT, LOCAL]
        .iter()
        .any(|taken| mode.eq_ignore_ascii_case(taken));
    !is_taken && key_path::is_bare(mode)
}

/// Leaves out the texts given to [`Loader::env`] and [`Loader::set`], because they may be secret.
impl fmt::Debug for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Loader")
            .field("dir", &self.dir)
            .field("env_prefix", &self.env_prefix)
            .field("env_vars", &self.env_vars)
            .finish_non_exhaustive()
    }
}
