use std::time::{SystemTime, UNIX_EPOCH};

use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub sid: Uuid,
    pub exp: usize,
    pub iat: usize,
}

#[derive(Clone)]
pub struct AuthKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl AuthKeys {
    pub fn new(secret: &[u8]) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
        }
    }

    pub fn issue(
        &self,
        user_id: Uuid,
        session_id: Uuid,
        now_seconds: u64,
        expires_in: u64,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        let claims = Claims {
            sub: user_id,
            sid: session_id,
            iat: now_seconds as usize,
            exp: (now_seconds + expires_in) as usize,
        };
        encode(&Header::default(), &claims, &self.encoding)
    }

    pub fn verify(&self, token: &str) -> Result<Claims, jsonwebtoken::errors::Error> {
        decode::<Claims>(token, &self.decoding, &Validation::default()).map(|data| data.claims)
    }
}

pub fn unix_time_seconds() -> Result<u64, std::time::SystemTimeError> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_session_tokens_are_scoped_and_expire() {
        let keys = AuthKeys::new(b"test-secret-key-with-enough-bytes");
        let user = Uuid::new_v4();
        let session = Uuid::new_v4();
        let now = unix_time_seconds().unwrap();
        let token = keys.issue(user, session, now, 3600).unwrap();
        assert_eq!(keys.verify(&token).unwrap().sub, user);
        assert_eq!(keys.verify(&token).unwrap().sid, session);
        let expired = keys
            .issue(user, session, now.saturating_sub(600), 60)
            .unwrap();
        assert!(keys.verify(&expired).is_err());
    }
}
