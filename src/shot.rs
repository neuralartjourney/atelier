//! Image de contrôle : l'écran de l'appli, dessiné hors écran puis enregistré en PNG.
//! Aucune fenêtre n'est ouverte, donc rien ne prend la main à la personne.

use crate::render::{FOND, TEXTE};
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use std::path::Path;

const TAILLE: f32 = 16.0;

fn rvb(c: Color, defaut: Color) -> [u8; 3] {
    match c {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Reset => match defaut {
            Color::Rgb(r, g, b) => [r, g, b],
            _ => [0, 0, 0],
        },
        Color::Black => [0, 0, 0],
        Color::Red | Color::LightRed => [232, 112, 122],
        Color::Green | Color::LightGreen => [150, 200, 120],
        Color::Yellow | Color::LightYellow => [230, 192, 120],
        Color::Blue | Color::LightBlue => [120, 176, 240],
        Color::Magenta | Color::LightMagenta => [190, 150, 235],
        Color::Cyan | Color::LightCyan => [110, 196, 170],
        Color::Gray => [170, 174, 182],
        Color::DarkGray => [84, 90, 102],
        Color::White => [235, 238, 242],
        Color::Indexed(_) => [200, 200, 200],
    }
}

fn polices() -> Vec<fontdue::Font> {
    let racine = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    let candidats = [
        format!("{racine}\\Fonts\\consola.ttf"),
        format!("{racine}\\Fonts\\CascadiaMono.ttf"),
        format!("{racine}\\Fonts\\lucon.ttf"),
        format!("{racine}\\Fonts\\cour.ttf"),
        format!("{racine}\\Fonts\\seguisym.ttf"),
        format!("{racine}\\Fonts\\segoeui.ttf"),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
        "/System/Library/Fonts/Menlo.ttc".to_string(),
    ];
    candidats
        .iter()
        .filter_map(|c| std::fs::read(c).ok())
        .filter_map(|octets| fontdue::Font::from_bytes(octets, fontdue::FontSettings::default()).ok())
        .collect()
}

struct Image {
    largeur: usize,
    hauteur: usize,
    points: Vec<u8>,
}

impl Image {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: [u8; 3]) {
        for j in y..(y + h).min(self.hauteur) {
            for i in x..(x + w).min(self.largeur) {
                let p = (j * self.largeur + i) * 3;
                self.points[p..p + 3].copy_from_slice(&c);
            }
        }
    }
    fn melanger(&mut self, x: i32, y: i32, c: [u8; 3], alpha: u8) {
        if x < 0 || y < 0 || x as usize >= self.largeur || y as usize >= self.hauteur || alpha == 0 {
            return;
        }
        let p = (y as usize * self.largeur + x as usize) * 3;
        let a = alpha as u32;
        for k in 0..3 {
            let fond = self.points[p + k] as u32;
            self.points[p + k] = ((c[k] as u32 * a + fond * (255 - a)) / 255) as u8;
        }
    }
}

/// Enregistre le contenu de l'écran (une grille de caractères colorés) dans un fichier PNG.
pub fn enregistrer(tampon: &Buffer, chemin: &Path, curseur: Option<(u16, u16)>) -> Result<(), String> {
    let polices = polices();
    let (cw, ch, montee) = match polices.first() {
        Some(p) => {
            let m = p.metrics('M', TAILLE);
            let lignes = p.horizontal_line_metrics(TAILLE);
            let haut = lignes.map(|l| (l.ascent - l.descent + l.line_gap).ceil()).unwrap_or(TAILLE * 1.25);
            let montee = lignes.map(|l| l.ascent).unwrap_or(TAILLE);
            ((m.advance_width.ceil() as usize).max(6), (haut as usize).max(12), montee)
        }
        None => (9, 19, 15.0),
    };
    let zone = tampon.area;
    let (colonnes, rangs) = (zone.width as usize, zone.height as usize);
    let marge = 10usize;
    let mut image = Image {
        largeur: colonnes * cw + 2 * marge,
        hauteur: rangs * ch + 2 * marge,
        points: Vec::new(),
    };
    let fond = rvb(FOND, FOND);
    image.points = fond.iter().copied().cycle().take(image.largeur * image.hauteur * 3).collect();

    for y in 0..rangs {
        for x in 0..colonnes {
            let Some(cellule) = tampon.cell((zone.x + x as u16, zone.y + y as u16)) else { continue };
            let (px, py) = (marge + x * cw, marge + y * ch);
            let mut c_fond = rvb(cellule.bg, FOND);
            let mut c_texte = rvb(cellule.fg, TEXTE);
            if cellule.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut c_fond, &mut c_texte);
            }
            if c_fond != fond {
                image.rect(px, py, cw, ch, c_fond);
            }
            let Some(car) = cellule.symbol().chars().next() else { continue };
            if car == ' ' {
                continue;
            }
            let Some(police) = polices.iter().find(|p| p.lookup_glyph_index(car) != 0) else {
                // Aucune police n'a ce signe : un petit pavé tient sa place.
                image.rect(px + cw / 4, py + ch / 3, cw / 2, ch / 3, c_texte);
                continue;
            };
            let (m, dessin) = police.rasterize(car, TAILLE);
            // Un signe venu d'une police de secours peut être plus large que la case : on le centre.
            let decalage = if m.width > cw { -((m.width - cw) as i32) / 2 } else { m.xmin };
            let gx = px as i32 + decalage;
            let gy = py as i32 + montee.round() as i32 - m.height as i32 - m.ymin;
            let gras = cellule.modifier.contains(Modifier::BOLD);
            for j in 0..m.height {
                for i in 0..m.width {
                    let a = dessin[j * m.width + i];
                    image.melanger(gx + i as i32, gy + j as i32, c_texte, a);
                    if gras {
                        image.melanger(gx + i as i32 + 1, gy + j as i32, c_texte, a / 2);
                    }
                }
            }
        }
    }
    if let Some((x, y)) = curseur {
        if (x as usize) < colonnes && (y as usize) < rangs {
            image.rect(marge + x as usize * cw, marge + y as usize * ch + 2, 2, ch.saturating_sub(4), rvb(TEXTE, TEXTE));
        }
    }

    if let Some(parent) = chemin.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| t!("Dossier de l'image impossible à créer : {e}", e = e))?;
    }
    let fichier = std::fs::File::create(chemin).map_err(|e| t!("Fichier image impossible à créer : {e}", e = e))?;
    let mut encodeur = png::Encoder::new(std::io::BufWriter::new(fichier), image.largeur as u32, image.hauteur as u32);
    encodeur.set_color(png::ColorType::Rgb);
    encodeur.set_depth(png::BitDepth::Eight);
    let mut ecrivain = encodeur.write_header().map_err(|e| t!("Écriture de l'image impossible : {e}", e = e))?;
    ecrivain.write_image_data(&image.points).map_err(|e| t!("Écriture de l'image impossible : {e}", e = e))?;
    Ok(())
}
