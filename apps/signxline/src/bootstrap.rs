//! Start-up: the master key, the store and its schema checks, the blobs.

use std::fmt;
use std::sync::{Arc, OnceLock};

use signxline_core::{KeyRing, MasterKey};
use signxline_fonts::Fonts;
use signxline_store::{BlobError, Blobs, SchemaState, Store, StoreError, store_from_url};

use crate::config::{Config, ConfigError, load_fonts};
use crate::seal::{self, Seal};

/// Everything a running signxline needs.
pub struct App {
    pub config: Config,
    pub store: Arc<dyn Store>,
    pub blobs: Blobs,
    pub keys: KeyRing,
    fonts: OnceLock<Fonts>,
    seal: OnceLock<Seal>,
}

impl App {
    /// The fonts that values are drawn with. The first call loads them, which
    /// `serve` does before it starts anything, in every role: the API lays out
    /// what a signer enters, and the worker draws it. The other commands need
    /// none.
    pub fn fonts(&self) -> Result<&Fonts, ConfigError> {
        if let Some(fonts) = self.fonts.get() {
            return Ok(fonts);
        }
        let fonts = load_fonts(&self.config.completion)?;
        Ok(self.fonts.get_or_init(|| fonts))
    }

    /// What finished files are sealed with. The first call reads the files of
    /// the `seal` section, which `serve` does before it starts anything.
    pub fn seal(&self) -> Result<&Seal, ConfigError> {
        if let Some(seal) = self.seal.get() {
            return Ok(seal);
        }
        let seal = seal::load(self)?;
        Ok(self.seal.get_or_init(|| seal))
    }
}

/// What start-up does to the database schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boot {
    /// Applies pending migrations (`signxline migrate`).
    Migrate,
    /// Refuses a database that isn't at this binary's schema (every other
    /// command that opens the store).
    Use,
}

#[derive(Debug)]
pub enum BootError {
    MissingMasterKey,
    BadMasterKey(String),
    Pending { db: i64, binary: i64 },
    NotInitialised,
    MasterKeyMismatch { expected: String, found: String },
    Store(StoreError),
    Blobs(BlobError),
}

impl fmt::Display for BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BootError::MissingMasterKey => f.write_str(
                "crypto.master_key or crypto.master_key_file is required; \
                 generate one with \"signxline keys generate-master\"",
            ),
            BootError::BadMasterKey(why) => write!(f, "the master key is unusable: {why}"),
            BootError::Pending { db, binary } => write!(
                f,
                "the database schema is at version {db} and this binary needs {binary}; \
                 run \"signxline migrate\" first"
            ),
            BootError::NotInitialised => {
                f.write_str("the database has no instance record; run \"signxline migrate\" first")
            }
            BootError::MasterKeyMismatch { expected, found } => write!(
                f,
                "master key does not match this database \
                 (database expects key id {expected}, configured key id is {found})"
            ),
            BootError::Store(StoreError::SchemaTooNew { db, binary }) => write!(
                f,
                "the database schema is at version {db}, newer than this binary's {binary}; \
                 use a newer signxline"
            ),
            BootError::Store(StoreError::MigrationMismatch { version, reason }) => write!(
                f,
                "migration {version} {reason} since it was applied; \
                 fix migrations with a new one, never by editing an applied one"
            ),
            BootError::Store(e) => write!(f, "{e}"),
            BootError::Blobs(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BootError {}

impl From<StoreError> for BootError {
    fn from(e: StoreError) -> Self {
        BootError::Store(e)
    }
}

fn master_key(config: &Config) -> Result<MasterKey, BootError> {
    let text = match (&config.crypto.master_key, &config.crypto.master_key_file) {
        (Some(key), _) => key.expose().to_owned(),
        (None, Some(path)) => std::fs::read_to_string(path)
            .map_err(|e| BootError::BadMasterKey(format!("cannot read {}: {e}", path.display())))?,
        (None, None) => return Err(BootError::MissingMasterKey),
    };
    MasterKey::from_base64(&text)
        .map_err(|_| BootError::BadMasterKey("it is not 32 bytes in base64".into()))
}

/// Opens everything, refusing to go on when the database and this binary or
/// its master key don't match.
pub async fn bootstrap(config: Config, boot: Boot) -> Result<App, BootError> {
    let master = master_key(&config)?;
    let found = master.id();
    let store = store_from_url(&config.store.url).await?;
    let mismatch = |expected: String| BootError::MasterKeyMismatch {
        expected,
        found: found.clone(),
    };
    match boot {
        Boot::Migrate => {
            // Every refusal comes before the first change: a newer or
            // altered schema (check_schema), then another instance's key.
            let state = store.check_schema(store.migrations()).await?;
            if !matches!(state, SchemaState::Empty { .. })
                && let Some(info) = store.instance().await?
                && info.master_key_id != found
            {
                return Err(mismatch(info.master_key_id));
            }
            store.migrate().await?;
        }
        Boot::Use => match store.check_schema(store.migrations()).await? {
            SchemaState::Current { .. } => {}
            SchemaState::Pending { db, binary } => return Err(BootError::Pending { db, binary }),
            SchemaState::Empty { binary } => return Err(BootError::Pending { db: 0, binary }),
        },
    }
    match store.instance().await? {
        Some(info) if info.master_key_id != found => return Err(mismatch(info.master_key_id)),
        Some(_) => {}
        None if boot == Boot::Migrate => match store.init_instance(&found).await {
            Ok(()) => {}
            // Another `migrate` recorded it first: fine if it is this key.
            Err(StoreError::Conflict(_)) => match store.instance().await? {
                Some(info) if info.master_key_id != found => {
                    return Err(mismatch(info.master_key_id));
                }
                _ => {}
            },
            Err(e) => return Err(e.into()),
        },
        None => return Err(BootError::NotInitialised),
    }
    let keys = KeyRing::new(master);
    let blobs = Blobs::new(&config.blobs, keys.clone()).map_err(BootError::Blobs)?;
    Ok(App {
        config,
        store,
        blobs,
        keys,
        fonts: OnceLock::new(),
        seal: OnceLock::new(),
    })
}
