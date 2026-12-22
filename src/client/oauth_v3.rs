use super::{Client, ClientBuilder};
use crate::{oauth::Session, Result};

impl Client {
    /// REST v3 client sharing the grant and token rotation with [`Self::from_session`].
    pub fn from_session_v3(session: Session) -> Result<Self> {
        Self::session_v3_builder(session).build()
    }

    /// Configure REST v3 requests without changing the session's REST v1 endpoint.
    pub fn session_v3_builder(session: Session) -> ClientBuilder {
        let mut builder = Self::session_builder(session);
        builder.oauth_v3 = true;
        builder
    }
}
