//! One installation per harness. The process owns the fixed loopback listener.
//! The key lives only in the operator's environment, separate from the file.
use super::*;
use bitrix24::oauth::{StoreError, StoreFuture, TokenStore};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct State {
    pub member: String,
    pub ready: bool,
    pub event_token: String,
    pub grant: Option<TokenSet>,
    pub generation: u64,
    pub rotating: bool,
    pub pending: Option<String>,
    pub owned: Vec<String>,
    pub removed: bool,
}

impl State {
    pub fn installation(&self, cfg: &Config) -> Option<Installation> {
        if self.removed || self.member.is_empty() || self.event_token.is_empty() {
            return None;
        }
        Some(Installation {
            client_id: cfg.id.clone(),
            member_id: self.member.clone(),
            domain: cfg.host.clone(),
            client_endpoint: cfg.endpoint(),
            application_token: self.event_token.clone(),
        })
    }

    pub fn remove(&mut self) {
        *self = Self {
            removed: true,
            ..Default::default()
        };
    }
}

pub struct Vault {
    key: LessSafeKey,
    context: Vec<u8>,
    file: PathBuf,
    current: Mutex<State>,
}

impl Vault {
    pub fn open(file: PathBuf, cfg: &Config, key: &[u8]) -> Result<Self> {
        let key = LessSafeKey::new(
            UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| "invalid vault key")?,
        );
        let context = format!(
            "v1\0{}\0{}\0{}\0{:?}",
            cfg.host, cfg.id, cfg.origin, cfg.region
        )
        .into_bytes();
        let state = match fs::read(&file) {
            Ok(mut buf) => {
                if buf.len() < 12 {
                    return Err("invalid state file");
                }
                let (nonce, encrypted) = buf.split_at_mut(12);
                let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| "bad nonce")?;
                let bytes = key
                    .open_in_place(nonce, Aad::from(&context), encrypted)
                    .map_err(|_| "key or test setup mismatch")?;
                serde_json::from_slice(bytes).map_err(|_| "invalid state file")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(_) => return Err("cannot open state file"),
        };
        Ok(Self {
            key,
            context,
            file,
            current: Mutex::new(state),
        })
    }

    pub fn read(&self) -> Result<State> {
        self.current
            .lock()
            .map(|s| s.clone())
            .map_err(|_| "state unavailable")
    }

    // Serialize the short local commits. No lock is held across network I/O.
    pub fn change(&self, apply: impl FnOnce(&mut State) -> Result<()>) -> Result<()> {
        let mut current = self.current.lock().map_err(|_| "state unavailable")?;
        let mut next = current.clone();
        apply(&mut next)?;
        let mut bytes = serde_json::to_vec(&next).map_err(|_| "cannot encode state")?;
        let nonce = random::<12>()?;
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(&self.context),
                &mut bytes,
            )
            .map_err(|_| "cannot seal state")?;
        let tmp = self.file.with_extension("new");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&tmp)
            .map_err(|_| "cannot create state file (check for interrupted write)")?;
        file.write_all(&nonce)
            .and_then(|()| file.write_all(&bytes))
            .and_then(|()| file.sync_all())
            .map_err(|_| "cannot write state file")?;
        drop(file);
        fs::rename(tmp, &self.file).map_err(|_| "cannot replace state file")?;
        *current = next;
        Ok(())
    }
}
impl TokenStore for Vault {
    fn load(&self) -> StoreFuture<'_, (u64, TokenSet)> {
        Box::pin(async {
            let s = self.read().map_err(|_| StoreError::Unavailable)?;
            if s.rotating || s.removed || !s.ready {
                return Err(StoreError::Unavailable);
            }
            Ok((s.generation, s.grant.ok_or(StoreError::Unavailable)?))
        })
    }
    fn before_refresh(&self, expected: u64) -> StoreFuture<'_, ()> {
        Box::pin(async move {
            let mut err = StoreError::Unavailable;
            self.change(|s| {
                if s.rotating
                    || s.removed
                    || !s.ready
                    || s.grant.is_none()
                    || s.generation != expected
                {
                    err = StoreError::Conflict;
                    return Err("rotation not allowed");
                }
                s.rotating = true;
                Ok(())
            })
            .map_err(|_| err)
        })
    }
    fn save<'a>(&'a self, expected: u64, pair: &'a TokenSet) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            let mut err = StoreError::Unavailable;
            self.change(|s| {
                if s.generation != expected || !s.rotating || s.removed || s.grant.is_none() {
                    err = StoreError::Conflict;
                    return Err("stale grant");
                }
                s.generation = expected.checked_add(1).ok_or("generation overflow")?;
                s.grant = Some(pair.clone());
                s.rotating = false;
                Ok(())
            })
            .map_err(|_| err)
        })
    }
}
