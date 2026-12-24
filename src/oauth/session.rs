use super::{Client, OAuthError, TokenSet};
use crate::endpoint::Endpoint;
use std::{future::Future, pin::Pin, sync::Arc};
use tokio::sync::{Mutex, RwLock};

/// The stored grant changed concurrently or the store is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreError {
    /// The saved version no longer matches the expected generation.
    Conflict,
    /// The store could not read or persist the grant.
    Unavailable,
}
/// Asynchronous read or conditional write in a token store.
pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

/// An application-provided store scoped to one grant (app, installation, user).
/// Initialize it with the exchanged pair before calling Session::load.
/// Save both tokens atomically and increment the version by one. A version
/// mismatch must return Conflict. Serialize refreshes across processes separately.
pub trait TokenStore: Send + Sync + 'static {
    /// Read a consistent snapshot of the version and both tokens for this grant.
    fn load(&self) -> StoreFuture<'_, (u64, TokenSet)>;
    /// Called once before exchanging a refresh token, including automatic
    /// refresh after an expired REST request. The default does nothing.
    /// A durable store can mark this version in flight and refuse to load
    /// it after a crash until save commits or the grant is reconciled.
    /// Returning an error prevents the network exchange. Retrying a
    /// pending save does not call this hook again.
    fn before_refresh(&self, _expected: u64) -> StoreFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    /// Atomically replace both tokens and advance the version by one.
    /// Return [StoreError::Conflict] if the stored version differs from `expected`.
    fn save<'a>(&'a self, expected: u64, pair: &'a TokenSet) -> StoreFuture<'a, ()>;
}

/// A single grant shared by clients, with serialized refresh and persistence.
#[derive(Clone)]
pub struct Session(Arc<Inner>);
struct Inner {
    client: Client,
    store: Arc<dyn TokenStore>,
    // Only refresh jobs take this gate. REST requests take a short read lock.
    gate: Mutex<()>,
    current: RwLock<State>,
    endpoint: String,
}
struct State {
    generation: u64,
    // pair.access_token, shared so a request snapshot does not copy it.
    access: Arc<str>,
    pair: TokenSet,
    pending: Option<TokenSet>,
    error: Option<OAuthError>,
}

impl Session {
    /// Recover a grant from durable storage.
    pub async fn load(client: Client, store: Arc<dyn TokenStore>) -> Result<Self, OAuthError> {
        let (generation, pair) = store.load().await.map_err(|_| OAuthError::Storage)?;
        pair.validate(client.local)?;
        Ok(Self(Arc::new(Inner {
            endpoint: pair.client_endpoint.clone(),
            client,
            store,
            gate: Mutex::new(()),
            current: RwLock::new(State {
                generation,
                access: pair.access_token.as_str().into(),
                pair,
                pending: None,
                error: None,
            }),
        })))
    }
    pub(crate) fn endpoint(&self) -> &str {
        &self.0.endpoint
    }
    pub(crate) fn local(&self) -> bool {
        self.0.client.local
    }
    pub(crate) async fn snapshot(&self) -> Result<(u64, Arc<str>), OAuthError> {
        let s = self.0.current.read().await;
        if let Some(e) = s.error {
            return Err(e);
        }
        Ok((s.generation, s.access.clone()))
    }

    pub(crate) async fn refresh(&self, generation: u64) -> Result<(), OAuthError> {
        self.run(Some(generation)).await
    }
    /// Request an immediate rotation of the current grant, for example
    /// before a long-running job. Concurrent rotations of the same
    /// generation share one exchange. Persist through the configured store.
    pub async fn refresh_now(&self) -> Result<(), OAuthError> {
        let generation = self.snapshot().await?.0;
        self.refresh(generation).await
    }

    /// Retry persistence of the already issued pair, without another grant.
    pub async fn retry_save(&self) -> Result<(), OAuthError> {
        self.run(None).await
    }

    async fn run(&self, generation: Option<u64>) -> Result<(), OAuthError> {
        // A caller whose generation was already rotated or failed gets the
        // same answer rotate() would give, without queueing on the gate.
        if let Some(generation) = generation {
            if let Some(settled) = self.0.current.read().await.settled(generation) {
                return settled;
            }
        }
        let shared = self.0.clone();
        // Dropping a request future must not cancel an in-flight rotation.
        tokio::spawn(async move {
            let _owner = shared.gate.lock().await;
            let result = shared.rotate(generation).await;
            if let Err(error) = result {
                shared.current.write().await.error = Some(error);
            }
            result
        })
        .await
        .map_err(|_| OAuthError::Unavailable)?
    }
}
impl State {
    /// The outcome of refreshing `generation` when no exchange is needed:
    /// the stored failure, or success because it was already rotated.
    fn settled(&self, generation: u64) -> Option<Result<(), OAuthError>> {
        if let Some(e) = self.error {
            return Some(Err(e));
        }
        (generation != self.generation).then_some(Ok(()))
    }
}
impl Inner {
    async fn rotate(&self, expired: Option<u64>) -> Result<(), OAuthError> {
        let (version, old, pending) = {
            let state = self.current.read().await;
            if let Some(generation) = expired {
                if let Some(settled) = state.settled(generation) {
                    return settled;
                }
            } else if state.pending.is_none() {
                return state.error.map_or(Ok(()), Err);
            }
            (state.generation, state.pair.clone(), state.pending.clone())
        };
        let next = version.checked_add(1).ok_or(OAuthError::Storage)?;
        let canonical =
            |p: &TokenSet| Endpoint::parse(&p.client_endpoint, self.client.local, true).ok();
        let original = canonical(&old).ok_or(OAuthError::Invalid)?;
        let same_grant = |new: &TokenSet| {
            new.member_id == old.member_id
                && new.user_id == old.user_id
                && canonical(new).as_ref() == Some(&original)
        };
        let pair = match pending {
            Some(pair) => pair,
            None => {
                self.store
                    .before_refresh(version)
                    .await
                    .map_err(|e| match e {
                        StoreError::Conflict => OAuthError::Conflict,
                        StoreError::Unavailable => OAuthError::Storage,
                    })?;
                self.client.refresh_token(&old.refresh_token).await?
            }
        };
        if !same_grant(&pair) {
            return Err(OAuthError::Identity);
        }
        let (generation, pair) = match self.store.save(version, &pair).await {
            Ok(()) => (next, pair),
            Err(StoreError::Unavailable) => {
                let mut state = self.current.write().await;
                state.pending = Some(pair);
                state.error = Some(OAuthError::Storage);
                return Err(OAuthError::Storage);
            }
            Err(StoreError::Conflict) => {
                let (v, stored) = self.store.load().await.map_err(|_| OAuthError::Conflict)?;
                stored.validate(self.client.local)?;
                if v <= version || !same_grant(&stored) {
                    return Err(OAuthError::Conflict);
                }
                (v, stored)
            }
        };
        *self.current.write().await = State {
            generation,
            access: pair.access_token.as_str().into(),
            pair,
            pending: None,
            error: None,
        };
        Ok(())
    }
}
