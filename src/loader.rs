use std::{env, ffi::OsString, fmt, path::PathBuf};

use crate::{
    Config, Error, KeyPath, Origin, key_path,
    layer::{
        environment::{self, Variable, Variables},
        file,
    },
    reference::{Template, resolve},
    tree::{Node, Value},
};

const RUN_MODE_KEY: &str = "run_mode";
const RUN_MODE_VARIABLE: &str = "RUN_MODE";

/// Loads a directory of TOML files, and optionally environment variables, into a [`Config`].
///
/// Layers, where each overrides the ones before it:
///
/// 1. `default.toml`, which must exist
/// 2. `{run_mode}.toml`, if a run mode is selected, in which case it must exist
/// 3. `local.toml`, if it exists
/// 4. environment variables that [`env_prefix`](Self::env_prefix) or [`env_var`](Self::env_var)
///    lets in
/// 5. values that the program [`set`](Self::set)s, such as command-line flags
///
/// The run mode comes from [`run_mode`](Self::run_mode), or else the `RUN_MODE` variable, or else
/// the `run_mode` key in `default.toml`. The result is available to references and types as
/// `run_mode`.
#[derive(Clone)]
#[must_use]
pub struct Loader {
    dir: PathBuf,
    run_mode: Option<String>,
    env_prefix: Option<String>,
    env_vars: Vec<(String, String)>,
    variables: Option<Variables>,
    values: Vec<(String, String, Origin)>,
}

impl Loader {
    /// Loads from `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            run_mode: None,
            env_prefix: None,
            env_vars: Vec::new(),
            variables: None,
            values: Vec::new(),
        }
    }

    /// Selects a run mode, whatever `RUN_MODE` and `default.toml` say.
    pub fn run_mode(mut self, mode: impl Into<String>) -> Self {
        self.run_mode = Some(mode.into());
        self
    }

    /// Lets environment variables override values. With the prefix `APP`, the variable
    /// `APP_SERVER__PORT` sets `server.port`. Keys are in lower case.
    ///
    /// The text of a variable takes the type of the value it replaces, or else of its field.
    /// References in it are not resolved. Variables have no order, so two that set the same value
    /// are an error.
    pub fn env_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.env_prefix = Some(prefix.into());
        self
    }

    /// Lets the environment variable called exactly `name` set the value at `key`, such as
    /// `server.port`. When several are for one key, the first that is set counts.
    ///
    /// [`env_prefix`](Self::env_prefix) then ignores that variable, even if it has the prefix.
    pub fn env_var(mut self, name: impl Into<String>, key: impl Into<String>) -> Self {
        self.env_vars.push((name.into(), key.into()));
        self
    }

    /// Sets the value at `key`, over every other layer and over earlier calls. This is how
    /// command-line flags take part.
    ///
    /// The text is read in the way a variable's is. Error messages say that it came from `source`,
    /// such as `flag --port`.
    pub fn set(
        mut self,
        key: impl Into<String>,
        text: impl Into<String>,
        source: impl AsRef<str>,
    ) -> Self {
        let origin = Origin::Program(source.as_ref().into());
        self.values.push((key.into(), text.into(), origin));
        self
    }

    /// Uses these variables in place of the process environment, which keeps tests independent of
    /// the machine they run on.
    ///
    /// A blank variable is an empty value. Leave blank ones out here if they should count as unset:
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
                .map(|(name, value)| (name.into(), value.into()))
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
        let variables = self
            .variables
            .clone()
            .unwrap_or_else(|| env::vars_os().collect());

        let path = self.path("default");
        let mut tree = file::read(&path)?.ok_or(Error::MissingDefault { path })?;
        let mut references = tree.references();
        let declared = tree.child(RUN_MODE_KEY).map(|node| node.origin.clone());

        let run_mode = self.select_run_mode(&tree, &variables)?;
        let mode_file = run_mode.as_ref().map(|(mode, origin)| {
            let path = self.path(mode);
            file::read(&path)?.ok_or_else(|| Error::MissingRunMode {
                mode: mode.clone(),
                origin: origin.clone(),
                path,
            })
        });
        let local_file = file::read(&self.path("local"))?;
        for layer in mode_file.transpose()?.into_iter().chain(local_file) {
            references.extend(layer.references());
            tree.merge(layer)?;
        }
        let names = self.env_vars.iter();
        let names: Result<Vec<_>, Error> = names
            .map(|(name, key)| Ok((name.clone(), parse_key(key)?)))
            .collect();
        let prefix = self.env_prefix.as_deref();
        for Variable { key, text, origin } in environment::read(&names?, prefix, &variables)? {
            tree.set(key.segments(), &text, &origin)?;
        }
        for (key, text, origin) in &self.values {
            tree.set(parse_key(key)?.segments(), text, origin)?;
        }

        if let Some(node) = tree.child(RUN_MODE_KEY)
            && Some(&node.origin) != declared.as_ref()
        {
            return Err(Error::MisplacedRunMode {
                origin: node.origin.clone(),
            });
        }
        if let (Some((mode, origin)), Value::Table(entries)) = (run_mode, &mut tree.value) {
            let node = Node::new(Value::Variable(mode), origin);
            entries.insert(RUN_MODE_KEY.to_owned(), node);
            references.push(KeyPath::default().join(RUN_MODE_KEY));
        }

        let resolved = resolve(&tree)?;
        // This includes references that a later layer replaced. Overriding a derived value must
        // not make the values it was built from look unused.
        for target in references {
            if let Ok(Some(node)) = resolved.find(target.segments()) {
                node.read_all();
            }
        }
        Ok(Config(resolved))
    }

    fn path(&self, stem: &str) -> PathBuf {
        self.dir.join(format!("{stem}.toml"))
    }

    fn select_run_mode(
        &self,
        default: &Node<Template>,
        variables: &Variables,
    ) -> Result<Option<(String, Origin)>, Error> {
        let variable = variables
            .iter()
            .find(|(name, _)| name == RUN_MODE_VARIABLE)
            .map(|(_, value)| value);
        let (mode, origin) = if let Some(mode) = &self.run_mode {
            (
                Some(mode.as_str()),
                Origin::Program("Loader::run_mode".into()),
            )
        } else if let Some(value) = variable {
            (value.to_str(), Origin::Variable(RUN_MODE_VARIABLE.into()))
        } else if let Some(node) = default.child(RUN_MODE_KEY) {
            (literal(node), node.origin.clone())
        } else {
            return Ok(None);
        };
        match mode {
            Some(mode) if is_run_mode(mode) => Ok(Some((mode.to_owned(), origin))),
            _ => Err(Error::InvalidRunMode { origin }),
        }
    }
}

fn parse_key(key: &str) -> Result<KeyPath, Error> {
    KeyPath::parse(key).ok_or_else(|| Error::InvalidKey {
        text: key.to_owned(),
    })
}

fn is_run_mode(mode: &str) -> bool {
    !matches!(mode, "" | "default" | "local") && mode.chars().all(key_path::is_bare)
}

fn literal(node: &Node<Template>) -> Option<&str> {
    match &node.value {
        Value::String(template) => template.as_literal(),
        _ => None,
    }
}

/// Leaves out the texts given to [`Loader::env`] and [`Loader::set`], because they may be secret.
impl fmt::Debug for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Loader")
            .field("dir", &self.dir)
            .field("run_mode", &self.run_mode)
            .field("env_prefix", &self.env_prefix)
            .field("env_vars", &self.env_vars)
            .finish_non_exhaustive()
    }
}
