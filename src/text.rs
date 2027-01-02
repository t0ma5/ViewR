//! All words the app shows, in English and Spanish, and how sizes, dates and counts are written.
//!
//! The display language of Windows decides. There is no setting for it.

use std::sync::OnceLock;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};

windows_core::link!("kernel32.dll" "system" fn GetUserDefaultUILanguage() -> u16);
windows_core::link!("kernel32.dll" "system" fn FileTimeToSystemTime(from: *const FILETIME, to: *mut SYSTEMTIME) -> i32);
windows_core::link!("kernel32.dll" "system" fn SystemTimeToTzSpecificLocalTime(zone: *const core::ffi::c_void, from: *const SYSTEMTIME, to: *mut SYSTEMTIME) -> i32);

pub fn spanish() -> bool {
    static SPANISH: OnceLock<bool> = OnceLock::new();
    *SPANISH.get_or_init(|| {
        // for the pictures of the tests, which run on an English Windows
        if let Some(l) = std::env::var_os("VIEWR_LANGUAGE") {
            return l == "es";
        }
        const SPANISH_PRIMARY: u16 = 0x0A;
        unsafe { GetUserDefaultUILanguage() & 0x3FF == SPANISH_PRIMARY }
    })
}

macro_rules! words {
    ($($name:ident: $en:literal, $es:literal;)*) => {
        $(pub fn $name() -> &'static str { if spanish() { $es } else { $en } })*
        #[cfg(test)]
        pub const ALL: &[(&str, &str, &str)] = &[$((stringify!($name), $en, $es)),*];
    };
}

words! {
    // the top row
    grid: "Folder", "Carpeta";
    previous: "Previous", "Anterior";
    next: "Next", "Siguiente";
    edit: "Edit", "Editar";
    turn_right: "Turn right", "Girar a la derecha";
    turn_left: "Turn left", "Girar a la izquierda";
    delete: "Delete", "Eliminar";
    more: "More", "Más";
    back: "Back", "Volver";
    minimize: "Minimize", "Minimizar";
    maximize: "Maximize", "Maximizar";
    close: "Close", "Cerrar";

    // the menu
    open: "Open a picture", "Abrir una imagen";
    fit: "Fit to window", "Ajustar a la ventana";
    real_size: "Real size", "Tamaño real";
    full_screen: "Full screen", "Pantalla completa";
    slideshow: "Slideshow", "Presentación";
    details: "Details", "Detalles";
    rename: "Rename", "Cambiar nombre";
    copy_picture: "Copy picture", "Copiar imagen";
    copy_file: "Copy file", "Copiar archivo";
    copy_path: "Copy path", "Copiar ruta";
    show: "Show in folder", "Mostrar en la carpeta";
    open_with: "Open with another app", "Abrir con otra aplicación";
    settings: "Settings", "Ajustes";
    select_all: "Select all", "Seleccionar todo";
    select_picked: "Select picked", "Seleccionar las elegidas";
    compare: "Compare", "Comparar";
    pick: "Pick", "Elegir";
    copy_to: "Copy to a folder", "Copiar a una carpeta";
    move_to: "Move to a folder", "Mover a una carpeta";
    save_clean: "Save without place and camera", "Guardar sin lugar ni cámara";

    // pages without a picture
    empty: "No picture open", "Ninguna imagen abierta";
    nothing_here: "No pictures in this folder", "No hay imágenes en esta carpeta";
    cant_open: "This picture can't be opened", "No se puede abrir esta imagen";
    not_there: "This picture is no longer there", "Esta imagen ya no está";
    too_large: "This picture is too large", "Esta imagen es demasiado grande";
    no_codec: "Windows has no decoder for this kind of picture", "Windows no tiene un decodificador para este tipo de imagen";

    // messages
    undo: "Undo", "Deshacer";
    redo: "Redo", "Rehacer";
    cancel: "Cancel", "Cancelar";
    deleted: "Moved to the recycle bin", "Movida a la papelera";
    not_deleted: "It could not be deleted", "No se pudo eliminar";
    no_bin: "There is no recycle bin here, so nothing was deleted", "Aquí no hay papelera, así que no se eliminó nada";
    not_restored: "It could not be brought back. It is still in the recycle bin", "No se pudo recuperar. Sigue en la papelera";
    renamed: "Renamed", "Nombre cambiado";
    not_renamed: "It could not be renamed", "No se pudo cambiar el nombre";
    exists: "There is already a file with this name", "Ya hay un archivo con este nombre";
    not_allowed: "Windows doesn't allow changes here", "Windows no permite cambios aquí";
    in_use: "Another program is using it", "Otro programa lo está usando";
    bad_name: "A name can't be empty or have any of these: \\ / : * ? \" < > |", "Un nombre no puede estar vacío ni tener estos signos: \\ / : * ? \" < > |";
    path_copied: "Path copied", "Ruta copiada";
    picture_copied: "Picture copied", "Imagen copiada";
    file_copied: "File copied", "Archivo copiado";
    not_copied: "It could not be copied", "No se pudo copiar";
    only_turned_here: "Turned on the screen only. Save it in the editor to keep it", "Girada solo en pantalla. Guárdala en el editor para conservarla";
    not_turned: "It could not be turned", "No se pudo girar";
    not_started: "It could not be opened", "No se pudo abrir";
    first_picture: "This is the first picture", "Esta es la primera imagen";
    need_two: "Two pictures are needed to compare", "Hacen falta dos imágenes para comparar";
    not_all_done: "Not all files were copied or moved", "No se copiaron o movieron todos los archivos";
    last_picture: "This is the last picture", "Esta es la última imagen";

    // the editor
    crop: "Crop", "Recortar";
    colors: "Colors", "Colores";
    size: "Size", "Tamaño";
    free: "Free", "Libre";
    original: "Original", "Original";
    square: "Square", "1:1";
    straighten: "Straighten", "Enderezar";
    mirror: "Mirror", "Reflejar";
    brightness: "Brightness", "Brillo";
    contrast: "Contrast", "Contraste";
    warmth: "Warmth", "Calidez";
    saturation: "Color strength", "Intensidad del color";
    save_copy: "Save copy", "Guardar copia";
    replace: "Replace original", "Reemplazar original";
    replace_title: "Replace the original?", "¿Reemplazar el original?";
    replace_text: "The photo is changed for good. This can't be undone.", "La foto cambia para siempre. No se puede deshacer.";
    replace_button: "Replace", "Reemplazar";
    leave_title: "Leave without saving?", "¿Salir sin guardar?";
    leave_text: "Your changes to this photo are lost.", "Se pierden los cambios de esta foto.";
    leave_button: "Leave", "Salir";
    saving: "Saving", "Guardando";
    saved: "Saved", "Guardada";
    not_saved: "It could not be saved. The original is unchanged", "No se pudo guardar. El original no ha cambiado";
    copy_word: "edited", "editada";
    clean_word: "without details", "sin detalles";
    blocks: "Hide", "Ocultar";
    blocks_note: "Draw a box over a face, a name or a number. Click a box to remove it.", "Dibuja un cuadro sobre una cara, un nombre o un número. Haz clic en un cuadro para quitarlo.";
    blocks_safe: "In the saved photo nothing is left below it.", "En la foto guardada no queda nada debajo.";
    clean: "Without place and camera", "Sin lugar ni cámara";
    cant_edit: "This picture can't be edited", "Esta imagen no se puede editar";

    // details
    name: "Name", "Nombre";
    folder: "Folder", "Carpeta";
    taken: "Taken", "Tomada";
    changed: "Changed", "Modificada";
    file_size: "File size", "Tamaño del archivo";
    dimensions: "Dimensions", "Dimensiones";
    camera: "Camera", "Cámara";
    lens: "Lens", "Objetivo";
    exposure: "Exposure", "Exposición";
    focal: "Focal length", "Distancia focal";
    place: "Place", "Lugar";

    // settings
    viewing: "Viewing", "Visualización";
    light_theme: "Light theme", "Tema claro";
    light_note: "Photos stay on black", "Las fotos siguen sobre negro";
    keep_bar: "Always show the top row", "Mostrar siempre la fila superior";
    keep_bar_note: "Otherwise it fades away over the photo", "Si no, se desvanece sobre la foto";
    newest: "Newest pictures first", "Imágenes más nuevas primero";
    newest_note: "Otherwise by name, like in the file manager", "Si no, por nombre, como en el explorador de archivos";
    new_window: "New window for each picture", "Una ventana nueva para cada imagen";
    new_window_note: "When you open one from a folder", "Cuando abres una desde una carpeta";
    seconds: "Slideshow speed", "Velocidad de la presentación";
    windows: "Windows", "Windows";
    install: "Install ViewR", "Instalar ViewR";
    install_note: "For this user, without admin rights. Adds it to the start menu and to the default apps", "Para este usuario, sin permisos de administrador. Lo añade al menú Inicio y a las aplicaciones predeterminadas";
    update_note: "Another version is installed. This one takes its place", "Hay otra versión instalada. Esta ocupa su lugar";
    default_app: "Use ViewR for pictures", "Usar ViewR para las imágenes";
    default_note: "Opens the Windows settings. Choose ViewR there for each file type", "Abre la configuración de Windows. Elige ahí ViewR para cada tipo de archivo";
    remove: "Remove ViewR", "Quitar ViewR";
    remove_note: "Your pictures stay", "Tus imágenes se quedan";
    remove_title: "Remove ViewR?", "¿Quitar ViewR?";
    remove_text: "It is taken out of the start menu and the default apps. Your pictures stay.", "Se quita del menú Inicio y de las aplicaciones predeterminadas. Tus imágenes se quedan.";
    remove_button: "Remove", "Quitar";
    installed: "ViewR is installed", "ViewR está instalado";
    not_installed: "It could not be installed", "No se pudo instalar";
    removed: "ViewR is removed.", "ViewR se ha quitado.";
    not_removed: "ViewR could not be removed completely.", "ViewR no se pudo quitar del todo.";
    about: "About", "Acerca de";
    updates: "Check for updates", "Buscar actualizaciones";
    source: "Source code on GitHub", "Código fuente en GitHub";
    license: "License", "Licencia";
    license_note: "AGPL-3.0. Free software, without any warranty", "AGPL-3.0. Software libre, sin ninguna garantía";
    no_graphics: "ViewR can't draw on this PC.", "ViewR no puede dibujar en este PC.";
    picture_kind: "picture", "imagen";
    about_app: "Small, fast image viewer", "Visor de imágenes pequeño y rápido";
}

pub fn updates_note(version: &str) -> String {
    if spanish() {
        format!("Versión {version} en uso. Haz clic para ver la más reciente")
    } else {
        format!("Running version {version}. Click to see the latest release")
    }
}

pub fn seconds_note(n: u32) -> String {
    if spanish() {
        format!("{n} segundos por imagen. Haz clic para cambiar")
    } else {
        format!("{n} seconds for each picture. Click to change")
    }
}

pub fn place_of(at: usize, all: usize) -> String {
    format!("{} / {}", number(at as u64), number(all as u64))
}

pub fn pictures(n: usize) -> String {
    let word = match (spanish(), n) {
        (true, 1) => "imagen",
        (true, _) => "imágenes",
        (false, 1) => "picture",
        _ => "pictures",
    };
    format!("{} {word}", number(n as u64))
}

pub fn selected(n: usize) -> String {
    match (spanish(), n) {
        (true, 1) => "1 seleccionada".to_string(),
        (true, _) => format!("{} seleccionadas", number(n as u64)),
        _ => format!("{} selected", number(n as u64)),
    }
}

pub fn deleted_many(n: usize) -> String {
    match (spanish(), n) {
        (_, 1) => deleted().to_string(),
        (true, _) => format!("{} movidas a la papelera", pictures(n)),
        _ => format!("{} moved to the recycle bin", pictures(n)),
    }
}

pub fn deleted_some(n: usize, all: usize) -> String {
    if spanish() {
        format!("{} de {} movidas a la papelera. Las demás siguen ahí", number(n as u64), number(all as u64))
    } else {
        format!("{} of {} moved to the recycle bin. The others are still there", number(n as u64), number(all as u64))
    }
}

pub fn copied_to(n: usize, folder: &str) -> String {
    match (spanish(), n) {
        (true, 1) => format!("Copiada a {folder}"),
        (true, _) => format!("{} copiadas a {folder}", pictures(n)),
        (false, 1) => format!("Copied to {folder}"),
        _ => format!("{} copied to {folder}", pictures(n)),
    }
}

pub fn moved_to(n: usize, folder: &str) -> String {
    match (spanish(), n) {
        (true, 1) => format!("Movida a {folder}"),
        (true, _) => format!("{} movidas a {folder}", pictures(n)),
        (false, 1) => format!("Moved to {folder}"),
        _ => format!("{} moved to {folder}", pictures(n)),
    }
}

pub fn saved_as(name: &str) -> String {
    if spanish() {
        format!("Guardada como {name}")
    } else {
        format!("Saved as {name}")
    }
}

/// "3 × 2 pixels" with the megapixels behind it.
pub fn dimensions_of(w: u32, h: u32) -> String {
    let millions = decimal(w as f64 * h as f64 / 1e6, 1);
    format!("{w} × {h} · {millions} MP")
}

/// 2,481 or 2.481
pub fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(if spanish() { '.' } else { ',' });
        }
        out.push(c);
    }
    out
}

pub fn decimal(n: f64, digits: usize) -> String {
    let s = format!("{n:.digits$}");
    if spanish() {
        s.replace('.', ",")
    } else {
        s
    }
}

pub fn size_of(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..=999 => format!("{bytes} B"),
        1_000..=999_499 => format!("{} kB", (b / 1e3).round()),
        999_500..=999_949_999 => format!("{} MB", decimal(b / 1e6, 1)),
        _ => format!("{} GB", decimal(b / 1e9, 1)),
    }
}

fn month(m: u32) -> &'static str {
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    (if spanish() { ES } else { EN })[(m.clamp(1, 12) - 1) as usize]
}

/// "21 Nov 2025 · 14:05"
pub fn date(year: u32, m: u32, day: u32, hour: u32, minute: u32) -> String {
    format!("{day} {} {year} · {hour:02}:{minute:02}", month(m))
}

/// A time of the file system, in the time zone of this PC.
pub fn file_date(t: std::time::SystemTime) -> String {
    let Ok(since) = t.duration_since(std::time::UNIX_EPOCH) else { return String::new() };
    let ticks = (since.as_secs() + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0
        {
            return String::new();
        }
    }
    date(here.wYear as u32, here.wMonth as u32, here.wDay as u32, here.wHour as u32, here.wMinute as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_has_both_languages() {
        for (name, en, es) in ALL {
            assert!(!en.is_empty() && !es.is_empty(), "{name}");
            for t in [en, es] {
                assert!(!t.ends_with(' ') && !t.contains('!'), "{name}: {t}");
            }
        }
    }

    #[test]
    fn sizes() {
        let dot = |s: String| s.replace(',', ".");
        assert_eq!(size_of(999), "999 B");
        assert_eq!(size_of(5_000), "5 kB");
        assert_eq!(dot(size_of(999_600)), "1.0 MB");
        assert_eq!(dot(size_of(393_000_000)), "393.0 MB");
        assert_eq!(dot(size_of(14_100_000_000)), "14.1 GB");
    }

    #[test]
    fn numbers() {
        assert_eq!(number(7), "7");
        assert_eq!(number(2_481).replace('.', ","), "2,481");
        assert_eq!(number(1_000_000).replace('.', ","), "1,000,000");
    }
}
