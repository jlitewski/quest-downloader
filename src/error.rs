//! Errores tipados de QD.
//!
//! Un único error de aplicación con variantes por dominio. Evita comparar
//! cadenas para decidir el flujo (timeouts, sesión caducada, HTTP 500) y
//! centraliza en [`Display`] el mensaje que ve el usuario.
//!
//! Las variantes con `source` conservan la cadena original para diagnóstico;
//! [`std::error::Error::source`] la expone a quien quiera inspeccionarla.

use std::fmt;

use crate::lang::m;

pub(crate) type QdResult<T> = Result<T, QdError>;

/// Error de aplicación.
#[derive(Debug)]
pub(crate) enum QdError {
    // --- Cuenta y credenciales ---
    NotLinked,
    SessionExpired,
    NoChallenge,
    SessionMismatch,
    NoCredentials,
    NoAccountToken,
    NoProfileToken,
    NoLibrary,
    NoDownloadToken,
    InvalidFileId,
    NotEntitled,

    // --- Datos devueltos por Meta ---
    NotPcBuild,
    NoDownloadableZip,
    NotQuestBuild,
    NoQuestBuild,
    NotQuestApk,
    IncompleteAssets,
    Data(String),

    // --- Red y protocolos ---
    Network {
        context: String,
        source: reqwest::Error,
    },
    Timeout {
        context: &'static str,
    },
    Closed {
        before_finish: bool,
    },
    Rejected {
        step: String,
        status: u16,
        code: String,
    },
    Http500 {
        step: String,
        code: String,
    },
    Http {
        context: String,
        status: u16,
    },
    Protocol(String),
    NoPage,
    NoCookies,
    NoLogin,
    WindowNotOpen,
    SignInExpired,

    // --- Procesos y almacenamiento local ---
    Transport {
        context: String,
        source: std::io::Error,
    },
    Launch {
        context: String,
        source: std::io::Error,
    },
    Io {
        context: String,
        source: std::io::Error,
    },
    /// Solo lo produce DPAPI en Windows; en Linux nunca se construye.
    #[cfg_attr(not(windows), allow(dead_code))]
    Crypto,
    Json(serde_json::Error),
    Db(rusqlite::Error),

    // --- Mensajes ya localizados / no clasificados ---
    Unsupported(String),
    Message(String),
}

impl QdError {
    pub(crate) fn network(context: impl Into<String>, source: reqwest::Error) -> Self {
        Self::Network {
            context: context.into(),
            source,
        }
    }

    pub(crate) fn transport(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Transport {
            context: context.into(),
            source,
        }
    }

    pub(crate) fn launch(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Launch {
            context: context.into(),
            source,
        }
    }

    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    pub(crate) fn protocol(message: impl Into<String>) -> Self {
        Self::Protocol(message.into())
    }

    pub(crate) fn data(message: impl Into<String>) -> Self {
        Self::Data(message.into())
    }

    pub(crate) fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported(message.into())
    }

    pub(crate) fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }

    pub(crate) fn timeout(context: &'static str) -> Self {
        Self::Timeout { context }
    }

    /// ¿Es un timeout de transporte? Sustituye al antiguo `is_timeout(&str)`.
    pub(crate) fn is_timeout(&self) -> bool {
        match self {
            Self::Timeout { .. } => true,
            Self::Transport { source, .. } | Self::Io { source, .. } => matches!(
                source.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ),
            Self::Network { source, .. } => source.is_timeout(),
            _ => false,
        }
    }

    /// ¿Fue el error 500 de Meta (se ofrece el bypass de biblioteca)?
    pub(crate) fn is_http_500(&self) -> bool {
        matches!(
            self,
            Self::Http500 { .. }
                | Self::Rejected { status: 500, .. }
                | Self::Http { status: 500, .. }
        )
    }
}

impl fmt::Display for QdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lang = crate::cur_lang();
        let text = match self {
            Self::NotLinked => m(
                &lang,
                "Sin vincular: pulsa Vincular cuenta Meta.",
                "Not linked: press Link Meta account.",
            ),
            Self::SessionExpired => m(
                &lang,
                "Tu sesión de Meta caducó. Desvincula y vuelve a vincular.",
                "Your Meta session expired. Unlink and link again.",
            ),
            Self::NoChallenge => m(
                &lang,
                "Meta no devolvió el desafío de inicio de sesión.",
                "Meta did not return the sign-in challenge.",
            ),
            Self::SessionMismatch => m(
                &lang,
                "La respuesta no coincide con esta sesión.",
                "The response does not match this session.",
            ),
            Self::NoCredentials => m(
                &lang,
                "Meta no devolvió credenciales.",
                "Meta did not return credentials.",
            ),
            Self::NoAccountToken => m(
                &lang,
                "Meta no devolvió el token de cuenta.",
                "Meta did not return the account token.",
            ),
            Self::NoProfileToken => m(
                &lang,
                "Meta no devolvió el token del perfil Quest.",
                "Meta did not return the Quest profile token.",
            ),
            Self::NoLibrary => m(
                &lang,
                "Meta no devolvió tu biblioteca. Vuelve a vincular.",
                "Meta did not return your library. Link again.",
            ),
            Self::NoDownloadToken => m(
                &lang,
                "Meta no devolvió el token de descarga. Vuelve a vincular.",
                "Meta did not return the download token. Link again.",
            ),
            Self::InvalidFileId => m(
                &lang,
                "Meta devolvió un id de archivo inválido.",
                "Meta returned an invalid file id.",
            ),
            Self::NotEntitled => m(
                &lang,
                "Este juego no está en tu cuenta de Meta. Añádelo en la Meta Store antes de descargar.",
                "This game is not in your Meta account. Add it in the Meta Store before downloading.",
            ),
            Self::NotPcBuild => m(
                &lang,
                "Lo que devolvió Meta no es un build de PC.",
                "What Meta returned is not a PC build.",
            ),
            Self::NoDownloadableZip => m(
                &lang,
                "Meta no devolvió ZIP descargable.",
                "Meta did not return a downloadable ZIP.",
            ),
            Self::NotQuestBuild => m(
                &lang,
                "Meta no devolvió un build de Quest para este juego.",
                "Meta did not return a Quest build for this game.",
            ),
            Self::NoQuestBuild => m(
                &lang,
                "Meta no devolvió ningún build descargable de Quest.",
                "Meta did not return any downloadable Quest build.",
            ),
            Self::NotQuestApk => m(
                &lang,
                "Lo que devolvió Meta no es un APK de Quest.",
                "What Meta returned is not a Quest APK.",
            ),
            Self::IncompleteAssets => m(
                &lang,
                "Meta devolvió una lista incompleta; no se descarga nada.",
                "Meta returned an incomplete list; nothing will be downloaded.",
            ),
            Self::Data(msg) | Self::Protocol(msg) | Self::Unsupported(msg) | Self::Message(msg) => {
                msg.clone()
            }
            Self::Network { context, source } => {
                if context.is_empty() {
                    source.to_string()
                } else {
                    format!("{context} ({source})")
                }
            }
            Self::Timeout { context } => {
                format!("{context}: {}", m(&lang, "tiempo agotado", "timed out"))
            }
            Self::Closed { before_finish } => {
                if *before_finish {
                    m(
                        &lang,
                        "La ventana de Meta se cerró antes de terminar.",
                        "The Meta window closed before finishing.",
                    )
                } else {
                    m(&lang, "La ventana de Meta se cerró.", "The Meta window closed.")
                }
            }
            Self::Rejected { step, status, code } => format!(
                "{step}: {} (http={status}, code={code}). {}",
                m(
                    &lang,
                    "Meta rechazó la petición",
                    "Meta rejected the request"
                ),
                m(
                    &lang,
                    "Desvincula y vuelve a vincular.",
                    "Unlink and link again."
                )
            ),
            Self::Http500 { step, code } => format!(
                "{step}: {} ({code}). {}",
                m(&lang, "Meta devolvió 500", "Meta returned 500"),
                m(
                    &lang,
                    "Suele ser de la cuenta: completa la verificación pendiente en meta.com, cierra sesiones antiguas y vuelve a vincular.",
                    "It is usually the account: complete the pending verification at meta.com, close old sessions and link again."
                )
            ),
            Self::Http { context, status } => format!("{context}: HTTP {status}."),
            Self::NoPage => m(&lang, "Sin pestaña.", "No browser tab."),
            Self::NoCookies => m(&lang, "Sin cookies de sesión.", "No session cookies."),
            Self::NoLogin => m(
                &lang,
                "La sesión de pedidos no está iniciada.",
                "The orders session is not signed in.",
            ),
            Self::WindowNotOpen => m(
                &lang,
                "La ventana de Meta no se abrió.",
                "The Meta window did not open.",
            ),
            Self::SignInExpired => m(
                &lang,
                "El inicio de sesión caducó.",
                "Sign-in expired.",
            ),
            Self::Transport { context, source } | Self::Launch { context, source } => {
                format!("{context}: {source}")
            }
            Self::Io { context, source } => {
                if context.is_empty() {
                    source.to_string()
                } else {
                    format!("{context}: {source}")
                }
            }
            Self::Crypto => m(&lang, "DPAPI falló.", "DPAPI failed."),
            Self::Json(e) => format!("{}: {e}", m(&lang, "Respuesta inválida", "Invalid response")),
            Self::Db(e) => e.to_string(),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for QdError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Network { source, .. } => Some(source),
            Self::Transport { source, .. }
            | Self::Launch { source, .. }
            | Self::Io { source, .. } => Some(source),
            Self::Json(source) => Some(source),
            Self::Db(source) => Some(source),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for QdError {
    fn from(source: reqwest::Error) -> Self {
        Self::Network {
            context: String::new(),
            source,
        }
    }
}

impl From<serde_json::Error> for QdError {
    fn from(source: serde_json::Error) -> Self {
        Self::Json(source)
    }
}

impl From<rusqlite::Error> for QdError {
    fn from(source: rusqlite::Error) -> Self {
        Self::Db(source)
    }
}

impl From<std::io::Error> for QdError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            context: String::new(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_classification_does_not_use_strings() {
        assert!(QdError::timeout("CDP").is_timeout());
        let io = std::io::Error::from(std::io::ErrorKind::WouldBlock);
        assert!(QdError::transport("WebSocket", io).is_timeout());
        assert!(!QdError::protocol("otra cosa").is_timeout());
    }

    #[test]
    fn server_errors_are_classified() {
        assert!(QdError::Http500 {
            step: "biblioteca".into(),
            code: "1".into()
        }
        .is_http_500());
        assert!(QdError::Rejected {
            step: "biblioteca".into(),
            status: 500,
            code: "1".into()
        }
        .is_http_500());
        assert!(!QdError::SessionExpired.is_http_500());
    }

    #[test]
    fn messages_stay_readable() {
        assert!(!QdError::NotLinked.to_string().is_empty());
        assert_eq!(QdError::message("hola").to_string(), "hola");
    }
}
