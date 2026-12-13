use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use schoolmoney_db::structs::DBUser;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserTokenClaims {
    pub first_name: String,
    pub last_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub user_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<i64>,

    iat: u64,
    exp: u64,
}


impl From<&DBUser> for UserTokenClaims {
    fn from(user: &DBUser) -> Self {
        let iat = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let exp = iat + Duration::from_hours(24).as_secs();

        Self {
            first_name: user.first_name.clone(),
            last_name: user.last_name.clone(),
            email: user.email.clone(),
            user_id: user.id,
            parent: user.parent,
            iat,
            exp,
        }
    }
}

pub enum DecodeError {
    InvalidToken,
    ParseFailed,
    Expired,
    Other,
}

impl DecodeError {
    pub fn text(&self) -> &'static str {
        match self {
            DecodeError::InvalidToken => "Invalid Token",
            DecodeError::ParseFailed => "Deserialization Failed",
            DecodeError::Expired => "Token expired",
            DecodeError::Other => "Error",
        }
    }
}

pub struct JWTManager {
    encoding_key: EncodingKey,
    decoding_key: DecodingKey,

    validation: Validation,
    algo: Algorithm,
}

impl JWTManager {
    
    
    
    
    
    pub fn new(secret: &str) -> JWTManager {
        let encoding_key = EncodingKey::from_base64_secret(secret).expect("valid base64 secret");
        let decoding_key = DecodingKey::from_base64_secret(secret).expect("valid base64 secret");

        let algo = Algorithm::HS384;
        let validation = Validation::new(algo);

        JWTManager {
            encoding_key,
            decoding_key,
            validation,
            algo,
        }
    }

    
    
    
    
    
    pub fn sign_token(&self, claims: impl Into<UserTokenClaims>) -> String {
        let claims = claims.into();
        encode(&Header::new(self.algo), &claims, &self.encoding_key).expect("valid algorithm")
    }

    
    pub fn validate_token(&self, token: &str) -> Result<UserTokenClaims, DecodeError> {
        match decode(token, &self.decoding_key, &self.validation) {
            Ok(token_data) => Ok(token_data.claims),
            Err(error) => match error.kind() {
                ErrorKind::InvalidToken | ErrorKind::Json(_) => Err(DecodeError::InvalidToken),
                ErrorKind::Utf8(_) => Err(DecodeError::InvalidToken),
                ErrorKind::ExpiredSignature => Err(DecodeError::Expired),
                _ => Err(DecodeError::Other),
            },
        }
    }
}
