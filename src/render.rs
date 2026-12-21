//! Mise en forme du texte pour l'écran : couleurs, retour à la ligne, Markdown simple, différences de fichiers.

use crate::tools::{LigneDiff, Tache};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const FOND: Color = Color::Rgb(17, 19, 24);
pub const TEXTE: Color = Color::Rgb(214, 218, 226);
pub const ACCENT: Color = Color::Rgb(110, 196, 170);
pub const GRIS: Color = Color::Rgb(124, 130, 142);
pub const SOMBRE: Color = Color::Rgb(84, 90, 102);
pub const ROUGE: Color = Color::Rgb(232, 112, 122);
pub const VERT: Color = Color::Rgb(150, 200, 120);
pub const JAUNE: Color = Color::Rgb(230, 192, 120);
pub const BLEU: Color = Color::Rgb(120, 176, 240);
pub const VIOLET: Color = Color::Rgb(190, 150, 235);

pub fn st(c: Color) -> Style {
    Style::default().fg(c)
}

pub fn gras(c: Color) -> Style {
    Style::default().fg(c).add_modifier(Modifier::BOLD)
}

pub fn largeur(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

fn propre(s: &str) -> String {
    s.replace('\t', "    ").replace('\r', "")
}

/// Coupe une chaîne pour qu'elle tienne dans une largeur d'écran.
pub fn tronquer(s: &str, max: usize) -> String {
    if largeur(s) <= max {
        return s.to_string();
    }
    let mut w = 0;
    let mut r = String::new();
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        r.push(c);
        w += cw;
    }
    r.push('…');
    r
}

/// Découpe une suite de morceaux colorés en lignes d'au plus `larg` colonnes, en coupant aux espaces.
pub fn envelopper(premier: &[Span<'static>], suite: &[Span<'static>], contenu: Vec<Span<'static>>, larg: usize) -> Vec<Line<'static>> {
    let larg = larg.max(12);
    let w_suite: usize = suite.iter().map(|s| largeur(&s.content)).sum();
    let mut lignes: Vec<Line<'static>> = Vec::new();
    let mut cour: Vec<Span<'static>> = premier.to_vec();
    let mut w: usize = premier.iter().map(|s| largeur(&s.content)).sum();
    let mut vide = true;
    let finir = |cour: &mut Vec<Span<'static>>, w: &mut usize, vide: &mut bool, lignes: &mut Vec<Line<'static>>| {
        lignes.push(Line::from(std::mem::replace(cour, suite.to_vec())));
        *w = w_suite;
        *vide = true;
    };
    for span in contenu {
        let style = span.style;
        let texte = propre(&span.content);
        let mut reste = texte.as_str();
        while !reste.is_empty() {
            let espace = reste.starts_with(' ');
            let fin = reste.find(|c: char| (c == ' ') != espace).unwrap_or(reste.len());
            let (jeton, apres) = reste.split_at(fin);
            reste = apres;
            let lw = largeur(jeton);
            if espace {
                if w + lw <= larg && !vide {
                    cour.push(Span::styled(jeton.to_string(), style));
                    w += lw;
                } else if vide && w + lw <= larg && lignes.is_empty() {
                    // indentation voulue en tout début de texte
                    cour.push(Span::styled(jeton.to_string(), style));
                    w += lw;
                } else if !vide {
                    finir(&mut cour, &mut w, &mut vide, &mut lignes);
                }
                continue;
            }
            if w + lw > larg && !vide {
                finir(&mut cour, &mut w, &mut vide, &mut lignes);
            }
            if w + lw <= larg {
                cour.push(Span::styled(jeton.to_string(), style));
                w += lw;
                vide = false;
                continue;
            }
            // Un mot plus long que la ligne : coupé lettre par lettre.
            let mut morceau = String::new();
            for c in jeton.chars() {
                let cw = c.width().unwrap_or(0);
                if w + cw > larg && !morceau.is_empty() {
                    cour.push(Span::styled(std::mem::take(&mut morceau), style));
                    finir(&mut cour, &mut w, &mut vide, &mut lignes);
                }
                morceau.push(c);
                w += cw;
            }
            if !morceau.is_empty() {
                cour.push(Span::styled(morceau, style));
                vide = false;
            }
        }
    }
    lignes.push(Line::from(cour));
    lignes
}

/// Gras `**…**` et code `` `…` `` à l'intérieur d'une ligne.
pub fn en_ligne(texte: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut cour = String::new();
    let mut est_gras = false;
    let car: Vec<char> = texte.chars().collect();
    let mut i = 0;
    let style_de = |g: bool| if g { base.add_modifier(Modifier::BOLD) } else { base };
    while i < car.len() {
        if car[i] == '`' {
            if let Some(fin) = car[i + 1..].iter().position(|&c| c == '`') {
                if !cour.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut cour), style_de(est_gras)));
                }
                let code: String = car[i + 1..i + 1 + fin].iter().collect();
                spans.push(Span::styled(code, st(BLEU)));
                i += fin + 2;
                continue;
            }
        }
        if car[i] == '*' && car.get(i + 1) == Some(&'*') {
            let ouvre = !est_gras && car[i + 2..].windows(2).any(|p| p == ['*', '*']);
            if est_gras || ouvre {
                if !cour.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut cour), style_de(est_gras)));
                }
                est_gras = !est_gras;
                i += 2;
                continue;
            }
        }
        cour.push(car[i]);
        i += 1;
    }
    if !cour.is_empty() {
        spans.push(Span::styled(cour, style_de(est_gras)));
    }
    spans
}

/// Markdown simple : titres, listes, citations, blocs de code.
pub fn markdown(texte: &str, larg: usize) -> Vec<Line<'static>> {
    let mut lignes: Vec<Line<'static>> = Vec::new();
    let mut en_code = false;
    for brute in texte.lines() {
        let brute = propre(brute);
        let rognee = brute.trim_start();
        if rognee.starts_with("```") {
            en_code = !en_code;
            if en_code {
                let langue = rognee.trim_start_matches('`').trim();
                let titre = if langue.is_empty() { t!("code").to_string() } else { langue.to_string() };
                lignes.push(Line::from(Span::styled(format!("  ┌ {titre}"), st(SOMBRE))));
            } else {
                lignes.push(Line::from(Span::styled("  └", st(SOMBRE))));
            }
            continue;
        }
        if en_code {
            let bord = [Span::styled("  │ ", st(SOMBRE))];
            lignes.extend(envelopper_code(&bord, &brute, larg));
            continue;
        }
        if rognee.is_empty() {
            lignes.push(Line::default());
            continue;
        }
        let indent = brute.len() - rognee.len();
        let dieses = rognee.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&dieses) && rognee[dieses..].starts_with(' ') {
            let titre = rognee[dieses..].trim();
            lignes.extend(envelopper(&[], &[], en_ligne(titre, gras(ACCENT)), larg));
            continue;
        }
        if let Some(cit) = rognee.strip_prefix("> ") {
            let bord = [Span::styled("▎ ", st(SOMBRE))];
            lignes.extend(envelopper(&bord, &bord, en_ligne(cit, st(GRIS)), larg));
            continue;
        }
        if let Some(item) = rognee.strip_prefix("- ").or_else(|| rognee.strip_prefix("* ")).or_else(|| rognee.strip_prefix("+ ")) {
            let marge = " ".repeat(indent.min(12));
            let p1 = [Span::raw(marge.clone()), Span::styled("• ", st(ACCENT))];
            let pn = [Span::raw(format!("{marge}  "))];
            lignes.extend(envelopper(&p1, &pn, en_ligne(item, st(TEXTE)), larg));
            continue;
        }
        let chiffres = rognee.chars().take_while(|c| c.is_ascii_digit()).count();
        if chiffres > 0 && chiffres <= 3 && rognee[chiffres..].starts_with(". ") {
            let marge = " ".repeat(indent.min(12));
            let numero = &rognee[..chiffres + 2];
            let p1 = [Span::raw(marge.clone()), Span::styled(numero.to_string(), st(ACCENT))];
            let pn = [Span::raw(format!("{marge}{}", " ".repeat(chiffres + 2)))];
            lignes.extend(envelopper(&p1, &pn, en_ligne(&rognee[chiffres + 2..], st(TEXTE)), larg));
            continue;
        }
        if rognee.chars().all(|c| c == '-' || c == '=' || c == '*') && rognee.len() >= 3 {
            lignes.push(Line::from(Span::styled("─".repeat(larg.min(40)), st(SOMBRE))));
            continue;
        }
        lignes.extend(envelopper(&[], &[], en_ligne(&brute, st(TEXTE)), larg));
    }
    lignes
}

/// Une ligne de code : coupée à la largeur sans chercher les espaces, pour garder l'alignement.
fn envelopper_code(bord: &[Span<'static>], ligne: &str, larg: usize) -> Vec<Line<'static>> {
    let w_bord: usize = bord.iter().map(|s| largeur(&s.content)).sum();
    let dispo = larg.max(w_bord + 8) - w_bord;
    let mut lignes = Vec::new();
    let mut cour = String::new();
    let mut w = 0;
    for c in ligne.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw > dispo {
            let mut spans = bord.to_vec();
            spans.push(Span::styled(std::mem::take(&mut cour), st(BLEU)));
            lignes.push(Line::from(spans));
            w = 0;
        }
        cour.push(c);
        w += cw;
    }
    let mut spans = bord.to_vec();
    spans.push(Span::styled(cour, st(BLEU)));
    lignes.push(Line::from(spans));
    lignes
}

/// Les lignes d'une différence de fichier, en rouge et vert, limitées à `max` lignes.
pub fn diff(lignes: &[LigneDiff], larg: usize, max: usize, marge: &str) -> Vec<Line<'static>> {
    let mut sortie = Vec::new();
    for l in lignes.iter().take(max) {
        if l.signe == '~' {
            sortie.push(Line::from(Span::styled(format!("{marge}     ⋯"), st(SOMBRE))));
            continue;
        }
        let (couleur, signe) = match l.signe {
            '+' => (VERT, '+'),
            '-' => (ROUGE, '-'),
            _ => (GRIS, ' '),
        };
        let tete = format!("{marge}{:>4} {signe} ", l.numero);
        let reste = larg.saturating_sub(largeur(&tete)).max(8);
        sortie.push(Line::from(vec![
            Span::styled(tete, st(if l.signe == ' ' { SOMBRE } else { couleur })),
            Span::styled(tronquer(&propre(&l.texte), reste), st(couleur)),
        ]));
    }
    if lignes.len() > max {
        sortie.push(Line::from(Span::styled(format!("{marge}     {}", t!("… {n} lignes de plus", n = lignes.len() - max)), st(SOMBRE))));
    }
    sortie
}

pub fn taches(liste: &[Tache], marge: &str) -> Vec<Line<'static>> {
    liste
        .iter()
        .map(|t| {
            let (case, style) = match t.etat.as_str() {
                "completed" => ("☑", st(GRIS)),
                "in_progress" => ("◐", gras(ACCENT)),
                _ => ("☐", st(TEXTE)),
            };
            Line::from(Span::styled(format!("{marge}{case} {}", t.texte), style))
        })
        .collect()
}
