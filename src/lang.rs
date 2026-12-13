//! Languages: UI strings and locale detection.
//!
//! Source strings are English. `tr` looks up the Spanish variant when the
//! active language is Spanish; `m` picks between an English/Spanish pair used
//! by internal messages.

use crate::store;

#[cfg(windows)]
pub(crate) fn sys_lang() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
    if n > 1 {
        let s = String::from_utf16_lossy(&buf[..(n as usize - 1).min(buf.len())]);
        if s.to_lowercase().starts_with("es") {
            return "es".into();
        }
    }
    "en".into()
}

#[cfg(not(windows))]
pub(crate) fn sys_lang() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(key) {
            if !v.is_empty() {
                return if v.to_lowercase().starts_with("es") {
                    "es".into()
                } else {
                    "en".into()
                };
            }
        }
    }
    "en".into()
}

pub(crate) fn eff_lang() -> String {
    match store::get(store::Setting::Lang).as_str() {
        code @ ("es" | "en") => code.into(),
        _ => sys_lang(),
    }
}

static CUR_LANG: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();

pub fn cur_lang() -> String {
    CUR_LANG
        .get()
        .and_then(|m| m.lock().ok())
        .map(|g| g.clone())
        .unwrap_or_else(sys_lang)
}

pub fn set_cur_lang(lang: &str) {
    match CUR_LANG.get() {
        Some(m) => {
            if let Ok(mut g) = m.lock() {
                *g = lang.to_string();
            }
        }
        None => {
            let _ = CUR_LANG.set(std::sync::Mutex::new(lang.to_string()));
        }
    }
}

/// Returns the text in the active language ("es" translates; the rest keeps English).
pub(crate) fn tr(lang: &str, en: &str) -> String {
    if lang != "es" {
        return en.to_string();
    }
    match en {
        "File" => "Archivo",
        "Refresh library  F5" => "Actualizar biblioteca  F5",
        "Exit  Alt+F4" => "Salir  Alt+F4",
        "View" => "Ver",
        "Library  Ctrl+1" => "Biblioteca  Ctrl+1",
        "Store  Ctrl+2" => "Tienda  Ctrl+2",
        "Store  Ctrl+1" => "Tienda  Ctrl+1",
        "Library  Ctrl+2" => "Biblioteca  Ctrl+2",
        "Downloads  Ctrl+3" => "Descargas  Ctrl+3",
        "Language" => "Idioma",
        "(current)" => "(actual)",
        "Not linked" => "Sin vincular",
        "Linked" => "Vinculado",
        "Link Meta account" => "Vincular cuenta Meta",
        "Unlink Meta account" => "Desvincular cuenta Meta",
        "Search the store…  (Ctrl+F)" => "Buscar en la tienda…  (Ctrl+F)",
        "Refresh" => "Actualizar",
        "Sync (F5)" => "Sincronizar (F5)",
        "Download" => "Descargar",
        "Download the selected game" => "Descargar el juego seleccionado",
        "Folder" => "Carpeta",
        "Open downloads folder" => "Abrir carpeta de descargas",
        "Open folder" => "Abrir carpeta",
        "Delete" => "Eliminar",
        "Delete card" => "Eliminar ficha",
        "Clear library" => "Eliminar biblioteca",
        "Clear the library ({n} cards)?" => "¿Vaciar la Biblioteca ({n} fichas)?",
        "Delete from library (Del)" => "Eliminar de la Biblioteca (Supr)",
        "Library" => "Biblioteca",
        "Store" => "Tienda",
        "Downloads" => "Descargas",
        "Your games (Ctrl+1)" => "Tus juegos (Ctrl+1)",
        "Search the Store (Ctrl+2)" => "Buscar en la Store (Ctrl+2)",
        "Your games (Ctrl+2)" => "Tus juegos (Ctrl+2)",
        "Search the Store (Ctrl+1)" => "Buscar en la Store (Ctrl+1)",
        "Downloads in progress (Ctrl+3)" => "Descargas en curso (Ctrl+3)",
        "ACCOUNT" => "CUENTA",
        "of" => "de",
        "linked" => "vinculados",
        "Details" => "Detalles",
        "Select a game" => "Selecciona un juego",
        "Status" => "Estado",
        "Price" => "Precio",
        "Size" => "Tamaño",
        "Publisher" => "Editor",
        "Package" => "Paquete",
        "Linked to your account" => "Vinculado a tu cuenta",
        "Unchecked" => "Sin comprobar",
        "Downloaded" => "Descargado",
        "Open in Store" => "Abrir en la Store",
        "Open download folder" => "Abrir carpeta de descarga",
        "Ready" => "Listo",
        "games" => "juegos",
        "cols" => "col",
        "in progress…" => "en curso…",
        "F5 refresh · Del delete · F1 help" => "F5 actualizar · Supr eliminar · F1 ayuda",
        "Search library…" => "Buscar en la biblioteca…",
        "Refresh library" => "Actualizar Biblioteca",
        "Import orders" => "Importar pedidos",
        "Importing orders…" => "Importando pedidos…",
        "No compatible browser found for importing purchase history (Chrome, Chromium, Edge or Firefox); your account link is unaffected." => "No se encontró un navegador compatible para importar el historial de pedidos (Chrome, Chromium, Edge o Firefox); la vinculación de la cuenta no se ve afectada.",
        "Rift downloads need Chrome, Chromium or Edge. Firefox is not supported for this step." => "Las descargas Rift necesitan Chrome, Chromium o Edge. Firefox no es compatible con este paso.",
        "Partial library: no compatible browser found for importing purchase history." => "Biblioteca parcial: no se encontró un navegador compatible para importar pedidos.",
        "Linking… finish in the browser" => "Vinculando… completa el navegador",
        "Linking…" => "Vinculando…",
        "Syncing library…" => "Sincronizando biblioteca…",
        "Importing orders… stay in the window" => "Importando pedidos… sigue en la ventana",
        "Error 500, click here to bypass" => "Error 500, pulsa aquí para bypass",
        "No games captured" => "Sin juegos capturados",
        "A download is being prepared, wait…" => "Ya hay una descarga preparándose, espera…",
        "Downloading Rift…" => "Descargando Rift…",
        "Connecting to Meta…" => "Conectando con Meta…",
        "Partial sync, completing via web…" => "Sync parcial, completando vía web…",
        "Rift downloaded." => "Rift descargado.",
        "Verified:" => "Verificado:",
        "Games imported:" => "Juegos importados:",
        "Link error" => "Error al vincular",
        "Import error" => "Error importando",
        "Error preparing the download" => "Error preparando la descarga",
        "Download error" => "Error al descargar",
        "Sync error" => "Error sincronizando",
        "This game is not in your Meta account. Add it in the Meta Store before downloading." => "Este juego no está en tu cuenta de Meta. Añádelo en la Meta Store antes de descargar.",
        "Add it to your Meta account (Open in Store) to download it." => "Añádelo a tu cuenta de Meta (Abrir en la Store) para poder descargar.",
        "Only saved in QD. To download, the game must be in your Meta account." => "Solo se guarda en QD. Para descargar, el juego debe estar en tu cuenta de Meta.",
        "Import list…" => "Importar lista…",
        "Search Meta Quest Store games…" => "Busca juegos de la Meta Quest Store…",
        "Search" => "Buscar",
        "Add to library" => "Añadir a Biblioteca",
        "Pause" => "Pausar",
        "Resume" => "Reanudar",
        "Cancel" => "Cancelar",
        "No downloads yet. Download from a game card." => "Sin descargas. Descarga desde una ficha.",
        "Link expired" => "Enlace caducado",
        "The download link expired. Start it again from the game card." => {
            "El enlace de descarga caducó. Iníciala de nuevo desde la tarjeta del juego."
        }
        "Remove «{n}» from the library?" => "¿Quitar «{n}» de la Biblioteca?",
        "Import my games" => "Importar mis juegos",
        "Paste your games (one per line):" => "Pega tus juegos (uno por línea):",
        "Import" => "Importar",
        "Base content" => "Contenido base",
        "data files" => "archivos de datos",
        "always included" => "siempre incluido",
        "Languages (optional)" => "Idiomas (opcional)",
        "No optional data." => "Sin datos opcionales.",
        "Total" => "Total",
        "more" => "más",
        "No download" => "Sin descarga",
        "Could not open the browser" => "No se pudo abrir el navegador",
        "Could not open Firefox" => "No se pudo abrir Firefox",
        "Headset server" => "Servidor visor",
        "Purchased" => "Comprado",
        "Start" => "Iniciar",
        "Stop" => "Detener",
        "Unnamed" => "Sin nombre",
        "Free" => "Gratis",
        "queued" => "en cola",
        "downloading" => "descargando",
        "paused" => "pausada",
        "done" => "hecha",
        "cancelled" => "cancelada",
        "text" => "textos",
        "data" => "datos",
        "audio" => "audio",
        "files" => "arch.",
        "English" => "Inglés",
        "French" => "Francés",
        "German" => "Alemán",
        "Italian" => "Italiano",
        "Spanish" => "Español",
        "Spanish (Latam)" => "Español (Latam)",
        "Japanese" => "Japonés",
        "Korean" => "Coreano",
        "Portuguese" => "Portugués",
        "Russian" => "Ruso",
        "Chinese" => "Chino",
        "Dutch" => "Neerlandés",
        "Polish" => "Polaco",
        "Arabic" => "Árabe",
        "Turkish" => "Turco",
        "Swedish" => "Sueco",
        "Danish" => "Danés",
        "Norwegian" => "Noruego",
        "Finnish" => "Finés",
        "Czech" => "Checo",
        "Hungarian" => "Húngaro",
        "Greek" => "Griego",
        "Thai" => "Tailandés",
        "Vietnamese" => "Vietnamita",
        "Indonesian" => "Indonesio",
        "Hebrew" => "Hebreo",
        "Hindi" => "Hindi",
        _ => en,
    }
    .to_string()
}

/// Chooses between the English and Spanish variant of an internal message.
pub(crate) fn m(lang: &str, en: &str, es: &str) -> String {
    if lang == "es" {
        es.into()
    } else {
        en.into()
    }
}

pub(crate) fn lang_detect(name: &str) -> Option<String> {
    let n = name.to_lowercase();
    if n.contains("english") || n.contains("en-us") {
        Some("English".into())
    } else if n.contains("french") {
        Some("French".into())
    } else if n.contains("german") {
        Some("German".into())
    } else if n.contains("italian") {
        Some("Italian".into())
    } else if n.contains("spanish") || n.contains("es-es") || n.contains("spain") {
        if n.contains("latam") || n.contains("419") {
            Some("Spanish (Latam)".into())
        } else {
            Some("Spanish".into())
        }
    } else if n.contains("japanese") || n.contains("ja-jp") {
        Some("Japanese".into())
    } else if n.contains("korean") || n.contains("ko-kr") {
        Some("Korean".into())
    } else if n.contains("portuguese") {
        Some("Portuguese".into())
    } else if n.contains("russian") {
        Some("Russian".into())
    } else if n.contains("chinese") {
        Some("Chinese".into())
    } else if n.contains("dutch") {
        Some("Dutch".into())
    } else if n.contains("polish") {
        Some("Polish".into())
    } else if n.contains("arabic") {
        Some("Arabic".into())
    } else if n.contains("turkish") {
        Some("Turkish".into())
    } else if n.contains("swedish") {
        Some("Swedish".into())
    } else if n.contains("danish") {
        Some("Danish".into())
    } else if n.contains("norwegian") {
        Some("Norwegian".into())
    } else if n.contains("finnish") {
        Some("Finnish".into())
    } else if n.contains("czech") {
        Some("Czech".into())
    } else if n.contains("hungarian") {
        Some("Hungarian".into())
    } else if n.contains("greek") {
        Some("Greek".into())
    } else if n.contains("thai") {
        Some("Thai".into())
    } else if n.contains("vietnamese") {
        Some("Vietnamese".into())
    } else if n.contains("indonesian") {
        Some("Indonesian".into())
    } else if n.contains("hebrew") {
        Some("Hebrew".into())
    } else if n.contains("hindi") {
        Some("Hindi".into())
    } else {
        lang_code(&n)
    }
}

/// Language codes between delimiters (e.g. pakchunk5-de-…).
/// Padded with '-' so it does not swallow substrings ("encode" is not "en").
pub(crate) fn lang_code(n: &str) -> Option<String> {
    let pad: String = n
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let pad = format!("-{pad}-");
    for (code, name) in [
        ("en", "English"),
        ("fr", "French"),
        ("de", "German"),
        ("it", "Italian"),
        ("es", "Spanish"),
        ("pt", "Portuguese"),
        ("nl", "Dutch"),
        ("pl", "Polish"),
        ("ru", "Russian"),
        ("ja", "Japanese"),
        ("ko", "Korean"),
        ("zh", "Chinese"),
        ("ar", "Arabic"),
        ("tr", "Turkish"),
        ("sv", "Swedish"),
        ("da", "Danish"),
        ("no", "Norwegian"),
        ("fi", "Finnish"),
        ("cs", "Czech"),
        ("hu", "Hungarian"),
        ("el", "Greek"),
        ("th", "Thai"),
        ("vi", "Vietnamese"),
        ("id", "Indonesian"),
        ("he", "Hebrew"),
        ("hi", "Hindi"),
    ] {
        if pad.contains(&format!("-{code}-")) {
            // Spanish Latam keeps its distinction.
            if code == "es" && (pad.contains("-latam-") || pad.contains("-419-")) {
                return Some("Spanish (Latam)".into());
            }
            return Some(name.into());
        }
    }
    None
}

pub(crate) fn is_lang_file(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("localiz")
        || n.contains("voice")
        || n.contains("subtitle")
        || n.contains("strings")
        || (n.starts_with("audio") && (n.contains('-') || n.contains('_')))
}

pub(crate) fn lang_kind(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n.contains("string") || n.contains("text") {
        "text"
    } else if n.contains("audio") || n.ends_with(".obb") {
        "audio"
    } else {
        "data"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_is_english_and_spanish_is_translated() {
        assert_eq!(tr("en", "Library"), "Library");
        assert_eq!(tr("es", "Library"), "Biblioteca");
        assert_eq!(tr("en", "Download"), "Download");
        assert_eq!(tr("es", "Download"), "Descargar");
    }

    #[test]
    fn internal_messages_pick_the_right_language() {
        assert_eq!(
            m("en", "Meta did not respond", "Meta no respondió"),
            "Meta did not respond"
        );
        assert_eq!(
            m("es", "Meta did not respond", "Meta no respondió"),
            "Meta no respondió"
        );
    }

    #[test]
    fn language_names_are_source_english() {
        assert_eq!(lang_detect("audio-en.ogg").as_deref(), Some("English"));
        assert_eq!(
            lang_detect("audio-es-Latam.ogg").as_deref(),
            Some("Spanish (Latam)")
        );
        assert_eq!(lang_kind("shared_text.pak"), "text");
        assert_eq!(tr("es", lang_kind("shared_text.pak")), "textos");
    }
}
