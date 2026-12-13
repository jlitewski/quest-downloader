//! Typed errors for QD.
//!
//! A single application error with per-domain variants. Avoids comparing
//! strings to decide the flow (timeouts, expired session, HTTP 500) and
//! centralizes the message the user sees in [`Display`].
//!
//! Variants with `source` keep the original chain for diagnostics;
//! [`std::error::Error::source`] exposes it to anyone who wants to inspect it.

use std::fmt;

use crate::lang::m;

pub(crate) type QdResult<T> = Result<T, QdError>;

/// Application error.
#[derive(Debug)]
pub(crate) enum QdError {
    // --- Account and credentials ---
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

    // --- Data returned by Meta ---
    NotPcBuild,
    NoDownloadableZip,
    NotQuestBuild,
    NoQuestBuild,
    NotQuestApk,
    IncompleteAssets,
    Data(String),

    // --- Network and protocols ---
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

    // --- Local processes and storage ---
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
    /// Only produced by DPAPI on Windows; never constructed on Linux.
    #[cfg_attr(not(windows), allow(dead_code))]
    Crypto,
    Json(serde_json::Error),
    Db(rusqlite::Error),

    // --- Already localized / unclassified messages ---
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

    /// Is it a transport timeout? Replaces the old `is_timeout(&str)`.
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

    /// Was it Meta's 500 error (is the library bypass offered)?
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
                "Not linked: press Link Meta account.", "Sin vincular: pulsa Vincular cuenta Meta.",
            ),
            Self::SessionExpired => m(
                &lang,
                "Your Meta session expired. Unlink and link again.", "Tu sesión de Meta caducó. Desvincula y vuelve a vincular.",
            ),
            Self::NoChallenge => m(
                &lang,
                "Meta did not return the sign-in challenge.", "Meta no devolvió el desafío de inicio de sesión.",
            ),
            Self::SessionMismatch => m(
                &lang,
                "The response does not match this session.", "La respuesta no coincide con esta sesión.",
            ),
            Self::NoCredentials => m(
                &lang,
                "Meta did not return credentials.", "Meta no devolvió credenciales.",
            ),
            Self::NoAccountToken => m(
                &lang,
                "Meta did not return the account token.", "Meta no devolvió el token de cuenta.",
            ),
            Self::NoProfileToken => m(
                &lang,
                "Meta did not return the Quest profile token.", "Meta no devolvió el token del perfil Quest.",
            ),
            Self::NoLibrary => m(
                &lang,
                "Meta did not return your library. Link again.", "Meta no devolvió tu biblioteca. Vuelve a vincular.",
            ),
            Self::NoDownloadToken => m(
                &lang,
                "Meta did not return the download token. Link again.", "Meta no devolvió el token de descarga. Vuelve a vincular.",
            ),
            Self::InvalidFileId => m(
                &lang,
                "Meta returned an invalid file id.", "Meta devolvió un id de archivo inválido.",
            ),
            Self::NotEntitled => m(
                &lang,
                "This game is not in your Meta account. Add it in the Meta Store before downloading.", "Este juego no está en tu cuenta de Meta. Añádelo en la Meta Store antes de descargar.",
            ),
            Self::NotPcBuild => m(
                &lang,
                "What Meta returned is not a PC build.", "Lo que devolvió Meta no es un build de PC.",
            ),
            Self::NoDownloadableZip => m(
                &lang,
                "Meta did not return a downloadable ZIP.", "Meta no devolvió ZIP descargable.",
            ),
            Self::NotQuestBuild => m(
                &lang,
                "Meta did not return a Quest build for this game.", "Meta no devolvió un build de Quest para este juego.",
            ),
            Self::NoQuestBuild => m(
                &lang,
                "Meta did not return any downloadable Quest build.", "Meta no devolvió ningún build descargable de Quest.",
            ),
            Self::NotQuestApk => m(
                &lang,
                "What Meta returned is not a Quest APK.", "Lo que devolvió Meta no es un APK de Quest.",
            ),
            Self::IncompleteAssets => m(
                &lang,
                "Meta returned an incomplete list; nothing will be downloaded.", "Meta devolvió una lista incompleta; no se descarga nada.",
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
                format!("{context}: {}", m(&lang, "timed out", "tiempo agotado"))
            }
            Self::Closed { before_finish } => {
                if *before_finish {
                    m(
                        &lang,
                        "The Meta window closed before finishing.", "La ventana de Meta se cerró antes de terminar.",
                    )
                } else {
                    m(&lang, "The Meta window closed.", "La ventana de Meta se cerró.")
                }
            }
            Self::Rejected { step, status, code } => format!(
                "{step}: {} (http={status}, code={code}). {}",
                m(
                    &lang,
                    "Meta rejected the request", "Meta rechazó la petición"
                ),
                m(
                    &lang,
                    "Unlink and link again.", "Desvincula y vuelve a vincular."
                )
            ),
            Self::Http500 { step, code } => format!(
                "{step}: {} ({code}). {}",
                m(&lang, "Meta returned 500", "Meta devolvió 500"),
                m(
                    &lang,
                    "It is usually the account: complete the pending verification at meta.com, close old sessions and link again.", "Suele ser de la cuenta: completa la verificación pendiente en meta.com, cierra sesiones antiguas y vuelve a vincular."
                )
            ),
            Self::Http { context, status } => format!("{context}: HTTP {status}."),
            Self::NoPage => m(&lang, "No browser tab.", "Sin pestaña."),
            Self::NoCookies => m(&lang, "No session cookies.", "Sin cookies de sesión."),
            Self::NoLogin => m(
                &lang,
                "The orders session is not signed in.", "La sesión de pedidos no está iniciada.",
            ),
            Self::WindowNotOpen => m(
                &lang,
                "The Meta window did not open.", "La ventana de Meta no se abrió.",
            ),
            Self::SignInExpired => m(
                &lang,
                "Sign-in expired.", "El inicio de sesión caducó.",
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
            Self::Crypto => m(&lang, "DPAPI failed.", "DPAPI falló."),
            Self::Json(e) => format!("{}: {e}", m(&lang, "Invalid response", "Respuesta inválida")),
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
            step: "library".into(),
            code: "1".into()
        }
        .is_http_500());
        assert!(QdError::Rejected {
            step: "library".into(),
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
