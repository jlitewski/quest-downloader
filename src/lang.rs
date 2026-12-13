//! Idiomas: cadenas de la interfaz y detección del locale.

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
    match store::get_setting("lang").as_str() {
        "es" | "en" => store::get_setting("lang"),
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

/// Devuelve el texto en el idioma activo ("en" traduce, resto conserva).
pub(crate) fn tr(lang: &str, es: &str) -> String {
    if lang != "en" {
        return es.to_string();
    }
    match es {        "Archivo" => "File",
        "Actualizar biblioteca  F5" => "Refresh library  F5",
        "Salir  Alt+F4" => "Exit  Alt+F4",
        "Ver" => "View",
        "Biblioteca  Ctrl+1" => "Library  Ctrl+1",
        "Tienda  Ctrl+2" => "Store  Ctrl+2",
        "Tienda  Ctrl+1" => "Store  Ctrl+1",
        "Biblioteca  Ctrl+2" => "Library  Ctrl+2",
        "Descargas  Ctrl+3" => "Downloads  Ctrl+3",
        "Idioma" => "Language",
        "(actual)" => "(current)",
        "Sin vincular" => "Not linked",
        "Vinculada" => "Linked",
        "Vincular cuenta Meta" => "Link Meta account",
        "Desvincular cuenta Meta" => "Unlink Meta account",
        "Buscar en la tienda…  (Ctrl+F)" => "Search the store…  (Ctrl+F)",
        "Actualizar" => "Refresh",
        "Sincronizar (F5)" => "Sync (F5)",
        "Descargar" => "Download",
        "Descargar el juego seleccionado" => "Download the selected game",
        "Carpeta" => "Folder",
        "Abrir carpeta de descargas" => "Open downloads folder",
        "Abrir carpeta" => "Open folder",
        "Eliminar" => "Delete",
        "Eliminar ficha" => "Delete card",
        "Eliminar biblioteca" => "Clear library",
        "¿Vaciar la Biblioteca ({n} fichas)?" => "Clear the library ({n} cards)?",
        "Eliminar de la Biblioteca (Supr)" => "Delete from library (Del)",
        "Biblioteca" => "Library",
        "Tienda" => "Store",
        "Descargas" => "Downloads",
        "Tus juegos (Ctrl+1)" => "Your games (Ctrl+1)",
        "Buscar en la Store (Ctrl+2)" => "Search the Store (Ctrl+2)",
        "Tus juegos (Ctrl+2)" => "Your games (Ctrl+2)",
        "Buscar en la Store (Ctrl+1)" => "Search the Store (Ctrl+1)",
        "Descargas en curso (Ctrl+3)" => "Downloads in progress (Ctrl+3)",
        "CUENTA" => "ACCOUNT",
        "de" => "of",
        "vinculados" => "linked",
        "Detalles" => "Details",
        "Selecciona un juego" => "Select a game",
        "Estado" => "Status",
        "Precio" => "Price",
        "Tamaño" => "Size",
        "Editor" => "Publisher",
        "Paquete" => "Package",
        "Vinculado" => "Linked",
        "Vinculado a tu cuenta" => "Linked to your account",
        "No vinculado" => "Not linked",
        "Sin comprobar" => "Unchecked",
        "Descargado" => "Downloaded",
        "Abrir en la Store" => "Open in Store",
        "Abrir carpeta de descarga" => "Open download folder",
        "Listo" => "Ready",
        "juegos" => "games",
        "col" => "cols",
        "en curso…" => "in progress…",
        "F5 actualizar · Supr eliminar · F1 ayuda" => "F5 refresh · Del delete · F1 help",
        "Buscar en la biblioteca…" => "Search library…",
        "Actualizar Biblioteca" => "Refresh library",
        "Importar pedidos" => "Import orders",
        "Importando pedidos…" => "Importing orders…",
        "No se encontró un navegador compatible para importar el historial de pedidos (Chrome, Chromium, Edge o Firefox); la vinculación de la cuenta no se ve afectada." => "No compatible browser found for importing purchase history (Chrome, Chromium, Edge or Firefox); your account link is unaffected.",
        "Las descargas Rift necesitan Chrome, Chromium o Edge. Firefox no es compatible con este paso." => "Rift downloads need Chrome, Chromium or Edge. Firefox is not supported for this step.",
        "Biblioteca parcial: no se encontró un navegador compatible para importar pedidos." => "Partial library: no compatible browser found for importing purchase history.",
        "Vinculando… completa el navegador" => "Linking… finish in the browser",
        "Vinculando…" => "Linking…",
        "Sincronizando biblioteca…" => "Syncing library…",
        "Importando pedidos… sigue en la ventana" => "Importing orders… stay in the window",
        "Error 500, pulsa aquí para bypass" => "Error 500, click here to bypass",
        "Sin juegos capturados" => "No games captured",
        "Ya hay una descarga preparándose, espera…" => "A download is being prepared, wait…",
        "Descargando Rift…" => "Downloading Rift…",
        "Conectando con Meta…" => "Connecting to Meta…",
        "Sync parcial, completando vía web…" => "Partial sync, completing via web…",
        "Rift descargado." => "Rift downloaded.",
        "Verificado:" => "Verified:",
        "Juegos importados:" => "Games imported:",
        "Error al vincular" => "Link error",
        "Error importando" => "Import error",
        "Error preparando la descarga" => "Error preparing the download",
        "Error al descargar" => "Download error",
        "Este juego no está en tu cuenta de Meta. Añádelo en la Meta Store antes de descargar." => "This game is not in your Meta account. Add it in the Meta Store before downloading.",
        "Añádelo a tu cuenta de Meta (Abrir en la Store) para poder descargar." => "Add it to your Meta account (Open in Store) to download it.",
        "Solo se guarda en QD. Para descargar, el juego debe estar en tu cuenta de Meta." => "Only saved in QD. To download, the game must be in your Meta account.",
        "Importar lista…" => "Import list…",
        "Busca juegos de la Meta Quest Store…" => "Search Meta Quest Store games…",
        "Buscar" => "Search",
        "Añadir a Biblioteca" => "Add to library",
        "Pausar" => "Pause",
        "Reanudar" => "Resume",
        "Cancelar" => "Cancel",
        "Sin descargas. Descarga desde una ficha." => "No downloads yet. Download from a game card.",
        "¿Quitar «{n}» de la Biblioteca?" => "Remove «{n}» from the library?",
        "Importar mis juegos" => "Import my games",
        "Pega tus juegos (uno por línea):" => "Paste your games (one per line):",
        "Importar" => "Import",
        "Contenido base" => "Base content",
        "archivos de datos" => "data files",
        "siempre incluido" => "always included",
        "Idiomas (opcional)" => "Languages (optional)",
        "Sin datos opcionales." => "No optional data.",
        "Total" => "Total",
        "más" => "more",
        "Sin descarga" => "No download",
        "No se pudo abrir el navegador" => "Could not open the browser",
        "Servidor visor" => "Headset server",
        "Comprado" => "Purchased",
        "Iniciar" => "Start",
        "Detener" => "Stop",
        "Sin nombre" => "Unnamed",
        "Gratis" => "Free",
        "en cola" => "queued",
        "descargando" => "downloading",
        "pausada" => "paused",
        "hecha" => "done",
        "cancelada" => "cancelled",
        "textos" => "text",
        "datos" => "data",
        "arch." => "files",
        "Inglés" => "English",
        "Francés" => "French",
        "Alemán" => "German",
        "Italiano" => "Italian",
        "Español" => "Spanish",
        "Español (Latam)" => "Spanish (Latam)",
        "Japonés" => "Japanese",
        "Coreano" => "Korean",
        "Portugués" => "Portuguese",
        "Ruso" => "Russian",
        "Chino" => "Chinese",
        "Neerlandés" => "Dutch",
        "Polaco" => "Polish",
        "Árabe" => "Arabic",
        "Turco" => "Turkish",
        "Sueco" => "Swedish",
        "Danés" => "Danish",
        "Noruego" => "Norwegian",
        "Finés" => "Finnish",
        "Checo" => "Czech",
        "Húngaro" => "Hungarian",
        "Griego" => "Greek",
        "Tailandés" => "Thai",
        "Vietnamita" => "Vietnamese",
        "Indonesio" => "Indonesian",
        "Hebreo" => "Hebrew",
        "Hindi" => "Hindi",
        _ => es,
    }
    .to_string()
}

/// Elige entre la variante española e inglesa de un mensaje interno.
pub(crate) fn m(lang: &str, es: &str, en: &str) -> String {
    if lang == "en" {
        en.into()
    } else {
        es.into()
    }
}

pub(crate) fn lang_detect(name: &str) -> Option<String> {
    let n = name.to_lowercase();
    if n.contains("english") || n.contains("en-us") {
        Some("Inglés".into())
    } else if n.contains("french") {
        Some("Francés".into())
    } else if n.contains("german") {
        Some("Alemán".into())
    } else if n.contains("italian") {
        Some("Italiano".into())
    } else if n.contains("spanish") || n.contains("es-es") || n.contains("spain") {
        if n.contains("latam") || n.contains("419") {
            Some("Español (Latam)".into())
        } else {
            Some("Español".into())
        }
    } else if n.contains("japanese") || n.contains("ja-jp") {
        Some("Japonés".into())
    } else if n.contains("korean") || n.contains("ko-kr") {
        Some("Coreano".into())
    } else if n.contains("portuguese") {
        Some("Portugués".into())
    } else if n.contains("russian") {
        Some("Ruso".into())
    } else if n.contains("chinese") {
        Some("Chino".into())
    } else if n.contains("dutch") {
        Some("Neerlandés".into())
    } else if n.contains("polish") {
        Some("Polaco".into())
    } else if n.contains("arabic") {
        Some("Árabe".into())
    } else if n.contains("turkish") {
        Some("Turco".into())
    } else if n.contains("swedish") {
        Some("Sueco".into())
    } else if n.contains("danish") {
        Some("Danés".into())
    } else if n.contains("norwegian") {
        Some("Noruego".into())
    } else if n.contains("finnish") {
        Some("Finés".into())
    } else if n.contains("czech") {
        Some("Checo".into())
    } else if n.contains("hungarian") {
        Some("Húngaro".into())
    } else if n.contains("greek") {
        Some("Griego".into())
    } else if n.contains("thai") {
        Some("Tailandés".into())
    } else if n.contains("vietnamese") {
        Some("Vietnamita".into())
    } else if n.contains("indonesian") {
        Some("Indonesio".into())
    } else if n.contains("hebrew") {
        Some("Hebreo".into())
    } else if n.contains("hindi") {
        Some("Hindi".into())
    } else {
        lang_code(&n)
    }
}

/// Códigos de idioma entre delimitadores (p. ej. pakchunk5-de-…).
/// Se acolcha con '-' para no tragar subcadenas ("encode" no es "en").
pub(crate) fn lang_code(n: &str) -> Option<String> {
    let pad: String = n
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let pad = format!("-{pad}-");
    for (code, name) in [
        ("en", "Inglés"),
        ("fr", "Francés"),
        ("de", "Alemán"),
        ("it", "Italiano"),
        ("es", "Español"),
        ("pt", "Portugués"),
        ("nl", "Neerlandés"),
        ("pl", "Polaco"),
        ("ru", "Ruso"),
        ("ja", "Japonés"),
        ("ko", "Coreano"),
        ("zh", "Chino"),
        ("ar", "Árabe"),
        ("tr", "Turco"),
        ("sv", "Sueco"),
        ("da", "Danés"),
        ("no", "Noruego"),
        ("fi", "Finés"),
        ("cs", "Checo"),
        ("hu", "Húngaro"),
        ("el", "Griego"),
        ("th", "Tailandés"),
        ("vi", "Vietnamita"),
        ("id", "Indonesio"),
        ("he", "Hebreo"),
        ("hi", "Hindi"),
    ] {
        if pad.contains(&format!("-{code}-")) {
            // Español Latam mantiene su distinción.
            if code == "es" && (pad.contains("-latam-") || pad.contains("-419-")) {
                return Some("Español (Latam)".into());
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
        "textos"
    } else if n.contains("audio") || n.ends_with(".obb") {
        "audio"
    } else {
        "datos"
    }
}
