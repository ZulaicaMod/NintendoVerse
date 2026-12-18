//! Nombre y versión de la aplicación (se ven en el título de la ventana).

pub const APP_NAME: &str = "NintendoVerse";
/// Versión que ve el usuario. Cargo exige semver (1.8.0-beta); el test de abajo las mantiene iguales.
pub const APP_VERSION: &str = "1.8-beta";

pub fn window_title() -> String {
    format!("{APP_NAME} {APP_VERSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titulo_lleva_nombre_y_version() {
        assert_eq!(window_title(), "NintendoVerse 1.8-beta");
    }

    #[test]
    fn version_visible_coincide_con_cargo() {
        // "1.8-beta" <-> "1.8.0-beta"
        assert_eq!(APP_VERSION.replacen('-', ".0-", 1), env!("CARGO_PKG_VERSION"));
    }
}
