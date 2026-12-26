//! Le dessin de l'écran de discussion (sous-module de ui.rs).

use super::{Accord, App, Bloc, EtatMoteur, EtatOutil, VERSION};
use crate::config::Mode;
use crate::render::{self, envelopper, gras, largeur, st, tronquer, ACCENT, BLEU, FOND, GRIS, JAUNE, ROUGE, SOMBRE, TEXTE, VERT, VIOLET};
use crate::tools::Vue;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use std::time::Duration;

const ROUE: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn couleur_mode(m: Mode) -> Color {
    match m {
        Mode::Normal => GRIS,
        Mode::AccepteModifs => VIOLET,
        Mode::Plan => BLEU,
        Mode::SansQuestion => JAUNE,
        Mode::ToutAutoriser => ROUGE,
    }
}

impl App {
    fn lignes_accueil(&self, larg: usize) -> Vec<Line<'static>> {
        let dedans = larg.clamp(40, 76) - 4;
        let duree = |d: &std::time::Instant| {
            let s = d.elapsed().as_secs();
            if s >= 60 { t!("{m} min {s} s", m = s / 60, s = format!("{:02}", s % 60)) } else { t!("{s} s", s = s) }
        };
        // L'état du moteur en quelques mots, et une ligne de détail quand il y a quelque chose à dire.
        let mut detail: Option<(String, Color)> = None;
        let (etat, couleur) = if self.pret() {
            (if self.moteur.is_some() { t!("prêt · lancé par Atelier").to_string() } else { t!("prêt").to_string() }, VERT)
        } else {
            match &self.etat_moteur {
                EtatMoteur::Preparation => (t!("recherche du moteur…").to_string(), JAUNE),
                EtatMoteur::Demarrage { depuis, ligne } => {
                    let l = ligne.trim().trim_start_matches("[strata]").trim();
                    let l = if l.is_empty() { t!("Le chargement prend une à trois minutes ; l'ordinateur peut ralentir.") } else { l };
                    detail = Some((l.to_string(), GRIS));
                    (t!("le modèle se charge… {duree}", duree = duree(depuis)), JAUNE)
                }
                EtatMoteur::Attente { depuis } => (t!("un moteur déjà lancé se charge… {duree}", duree = duree(depuis)), JAUNE),
                EtatMoteur::Bloque(t) => {
                    detail = Some((t.clone(), ROUGE));
                    (t!("non lancé : la carte graphique est prise").to_string(), ROUGE)
                }
                EtatMoteur::Impossible(t) => {
                    detail = Some((t.clone(), ROUGE));
                    (t!("le moteur n'a pas démarré").to_string(), ROUGE)
                }
                EtatMoteur::Rien => match (&self.sante, self.sante_connue) {
                    (Some(_), _) => (t!("le modèle se charge…").to_string(), JAUNE),
                    (None, true) => (t!("arrêté · /demarrer pour le lancer").to_string(), ROUGE),
                    (None, false) => (t!("vérification…").to_string(), GRIS),
                },
            }
        };
        let rangs: Vec<Vec<Span<'static>>> = vec![
            vec![Span::styled("◆ Atelier", gras(ACCENT)), Span::styled(format!("  {VERSION}"), st(GRIS))],
            vec![Span::styled(t!("  Assistant de code local, branché sur votre modèle"), st(TEXTE))],
            vec![],
            vec![
                Span::styled(t!("  Modèle   "), st(GRIS)),
                Span::styled(t!("{modele} · réflexion {effort}", effort = self.cfg.effort, modele = self.cfg.nom_affiche), st(TEXTE)),
            ],
            vec![
                Span::styled(t!("  Moteur   "), st(GRIS)),
                Span::styled(format!("{} · ", self.cfg.base_url.trim_start_matches("http://")), st(TEXTE)),
                Span::styled(etat, st(couleur)),
            ],
            vec![
                Span::styled(t!("  Dossier  "), st(GRIS)),
                Span::styled(tronquer(&self.cfg.cwd.display().to_string(), dedans.saturating_sub(11)), st(TEXTE)),
            ],
        ];
        let bord = st(SOMBRE);
        let mut lignes = vec![Line::from(Span::styled(format!("╭{}╮", "─".repeat(dedans + 2)), bord))];
        for r in rangs {
            let w: usize = r.iter().map(|s| largeur(&s.content)).sum();
            let mut spans = vec![Span::styled("│ ", bord)];
            spans.extend(r);
            spans.push(Span::raw(" ".repeat(dedans.saturating_sub(w))));
            spans.push(Span::styled(" │", bord));
            lignes.push(Line::from(spans));
        }
        lignes.push(Line::from(Span::styled(format!("╰{}╯", "─".repeat(dedans + 2)), bord)));
        if let Some((texte, c)) = detail {
            let p = [Span::raw(" ")];
            lignes.extend(envelopper(&p, &p, vec![Span::styled(texte, st(c))], larg));
        }
        lignes.push(Line::default());
        if self.blocs.is_empty() {
            lignes.push(Line::from(Span::styled(t!(" Écrivez ce que vous voulez faire, en français, puis Entrée. Par exemple :"), st(GRIS))));
            for ex in [
                t!("Explique-moi ce que fait ce projet"),
                t!("Trouve pourquoi le programme plante au démarrage et corrige-le"),
                t!("Ajoute un bouton « Exporter » et vérifie que tout se construit"),
            ] {
                lignes.push(Line::from(vec![Span::styled("   › ", st(ACCENT)), Span::styled(ex, st(TEXTE))]));
            }
            lignes.push(Line::default());
            lignes.push(Line::from(Span::styled(
                t!(" /aide : les commandes   ·   Maj+Tab : changer de mode   ·   Échap : interrompre"),
                st(SOMBRE),
            )));
            lignes.push(Line::from(Span::styled(
                t!(" /dossier C:\\chemin\\du\\projet : travailler dans un autre dossier que celui affiché ci-dessus"),
                st(SOMBRE),
            )));
            lignes.push(Line::default());
        }
        lignes
    }

    fn lignes_bloc(bloc: &Bloc, larg: usize, tout_montrer: bool) -> Vec<Line<'static>> {
        let mut l: Vec<Line<'static>> = Vec::new();
        match bloc {
            Bloc::Personne(t) => {
                let style = Style::default().fg(TEXTE).add_modifier(Modifier::BOLD);
                for (i, ligne) in t.lines().enumerate() {
                    let p1 = [Span::styled(if i == 0 { "› " } else { "  " }, gras(ACCENT))];
                    let pn = [Span::raw("  ")];
                    l.extend(envelopper(&p1, &pn, vec![Span::styled(ligne.to_string(), style)], larg));
                }
            }
            Bloc::Texte(t) => l.extend(render::markdown(t.trim_end(), larg)),
            Bloc::Reflexion { texte, debut, secondes } => {
                let italique = Style::default().fg(SOMBRE).add_modifier(Modifier::ITALIC);
                let titre = match secondes {
                    Some(s) => t!("∴ A réfléchi {s} s", s = s),
                    None => t!("∴ Réflexion en cours, {s} s", s = debut.elapsed().as_secs()),
                };
                l.push(Line::from(vec![
                    Span::styled(titre, Style::default().fg(VIOLET).add_modifier(Modifier::ITALIC)),
                    Span::styled(if tout_montrer { "" } else { t!("  (Ctrl+O pour la lire)") }, st(SOMBRE)),
                ]));
                let p = [Span::styled("  ", italique)];
                let corps: Vec<Line<'static>> = texte
                    .trim()
                    .lines()
                    .flat_map(|ligne| envelopper(&p, &p, vec![Span::styled(ligne.to_string(), italique)], larg))
                    .collect();
                if tout_montrer {
                    l.extend(corps);
                } else if secondes.is_none() {
                    // pendant qu'il réfléchit : les trois dernières lignes seulement
                    let n = corps.len();
                    l.extend(corps.into_iter().skip(n.saturating_sub(3)));
                }
            }
            Bloc::Outil { resume, etat, apercu, vue, .. } => {
                let (puce, couleur) = match etat {
                    EtatOutil::EnCours => ("◇ ", JAUNE),
                    EtatOutil::Ok => ("◆ ", ACCENT),
                    EtatOutil::Echec => ("◆ ", ROUGE),
                };
                let p1 = [Span::styled(puce, st(couleur))];
                let pn = [Span::raw("  ")];
                l.extend(envelopper(&p1, &pn, vec![Span::styled(resume.clone(), st(TEXTE))], larg));
                if !apercu.is_empty() {
                    let c = if *etat == EtatOutil::Echec { ROUGE } else { GRIS };
                    let p = [Span::styled("  └ ", st(SOMBRE))];
                    let ps = [Span::raw("    ")];
                    l.extend(envelopper(&p, &ps, vec![Span::styled(apercu.clone(), st(c))], larg));
                }
                match vue {
                    Vue::Diff { lignes, .. } => l.extend(render::diff(lignes, larg, 24, "  ")),
                    Vue::Taches(t) => l.extend(render::taches(t, "    ")),
                    Vue::Rien | Vue::Image(_) | Vue::Video { .. } => {}
                }
            }
            Bloc::Info(t) => {
                for ligne in t.lines() {
                    let p = [Span::raw("  ")];
                    l.extend(envelopper(&p, &p, vec![Span::styled(ligne.to_string(), st(GRIS))], larg));
                }
            }
            Bloc::Erreur(t) => {
                let p1 = [Span::styled("✗ ", gras(ROUGE))];
                let pn = [Span::raw("  ")];
                l.extend(envelopper(&p1, &pn, vec![Span::styled(t.clone(), st(ROUGE))], larg));
            }
        }
        l.push(Line::default());
        l
    }

    /// Les lignes de la zone de saisie et la place (colonne, rang) du curseur.
    fn lignes_saisie(&self, larg: usize) -> (Vec<Line<'static>>, (usize, usize)) {
        let dispo = larg.saturating_sub(2).max(8);
        let mut rangs: Vec<String> = vec![String::new()];
        let mut cur = (2usize, 0usize);
        let mut w = 0usize;
        for (i, &c) in self.saisie.car.iter().enumerate() {
            if c == '\n' {
                if i == self.saisie.curseur {
                    cur = (w + 2, rangs.len() - 1);
                }
                rangs.push(String::new());
                w = 0;
                continue;
            }
            let c = if c == '\t' { ' ' } else { c };
            let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if w + cw > dispo {
                rangs.push(String::new());
                w = 0;
            }
            if i == self.saisie.curseur {
                cur = (w + 2, rangs.len() - 1);
            }
            rangs.last_mut().unwrap().push(c);
            w += cw;
        }
        if self.saisie.curseur >= self.saisie.car.len() {
            cur = (w + 2, rangs.len() - 1);
        }
        if self.saisie.car.is_empty() {
            let invite = if self.occupe {
                t!("Écrivez au modèle : il lira votre message à la prochaine étape")
            } else if self.reprise.is_some() {
                t!("Tapez le numéro de la conversation à reprendre")
            } else {
                t!("Écrivez votre demande…  ( / pour les commandes )")
            };
            return (vec![Line::from(vec![Span::styled("› ", gras(ACCENT)), Span::styled(tronquer(invite, dispo), st(SOMBRE))])], cur);
        }
        let lignes = rangs
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                let p = if i == 0 { Span::styled("› ", gras(ACCENT)) } else { Span::raw("  ") };
                Line::from(vec![p, Span::styled(r, st(TEXTE))])
            })
            .collect();
        (lignes, cur)
    }

    fn lignes_accord(a: &Accord, larg: usize, haut_max: usize) -> Vec<Line<'static>> {
        let mut l: Vec<Line<'static>> = Vec::new();
        l.push(Line::from(Span::styled(tronquer(&a.demande.resume, larg), gras(TEXTE))));
        let options = if a.demande.toujours.is_some() { 3 } else { 2 };
        let reste = haut_max.saturating_sub(options + 3).max(3);
        match &a.demande.vue {
            Vue::Diff { lignes, ajouts, retraits } => {
                l.push(Line::from(Span::styled(
                    format!("{}   +{ajouts} −{retraits}", tronquer(&a.demande.detail, larg.saturating_sub(16))),
                    st(GRIS),
                )));
                l.extend(render::diff(lignes, larg, reste.saturating_sub(2), ""));
            }
            _ => {
                let p = [Span::raw("  ")];
                let mut corps: Vec<Line<'static>> = Vec::new();
                let mut explication = false;
                for ligne in a.demande.detail.lines() {
                    if ligne.is_empty() {
                        explication = true;
                    }
                    let style = if explication { st(GRIS) } else { st(BLEU) };
                    corps.extend(envelopper(&p, &p, vec![Span::styled(ligne.to_string(), style)], larg));
                }
                let n = corps.len();
                if n > reste {
                    corps.truncate(reste - 1);
                    corps.push(Line::from(Span::styled(t!("  … {n} lignes de plus", n = n + 1 - reste), st(SOMBRE))));
                }
                l.extend(corps);
            }
        }
        l.push(Line::default());
        let mut choix: Vec<String> = vec![t!("Oui").to_string()];
        if let Some(t) = &a.demande.toujours {
            choix.push(t.clone());
        }
        choix.push(t!("Non, et dire quoi faire à la place (Échap)").to_string());
        for (i, c) in choix.iter().enumerate() {
            let actif = i == a.choix;
            let style = if actif { gras(ACCENT) } else { st(TEXTE) };
            l.push(Line::from(Span::styled(tronquer(&format!("{} {}. {c}", if actif { "›" } else { " " }, i + 1), larg), style)));
        }
        l
    }

    pub fn dessiner(&mut self, f: &mut Frame) {
        self.image += 1;
        let zone = f.area();
        f.render_widget(Block::default().style(Style::default().bg(FOND).fg(TEXTE)), zone);
        if zone.width < 34 || zone.height < 10 {
            f.render_widget(Paragraph::new(t!("Fenêtre trop petite")), zone);
            return;
        }
        let larg = (zone.width as usize).saturating_sub(2);
        let deux_tiers = (zone.height as usize * 2 / 3).max(6);

        // --- le bas de l'écran : accord ou saisie, menu, état
        let (bas, curseur): (Vec<Line<'static>>, Option<(usize, usize)>) = match &self.accord {
            Some(a) => (Self::lignes_accord(a, larg.saturating_sub(4), deux_tiers), None),
            None => {
                let (l, c) = self.lignes_saisie(larg.saturating_sub(4));
                (l, Some(c))
            }
        };
        let haut_bas = (bas.len().min(deux_tiers) + 2) as u16;
        let menu = if self.accord.is_none() { self.menu() } else { Vec::new() };
        let haut_menu = menu.len().min(8) as u16;
        let haut_activite = if self.occupe { 1 + self.file.len().min(3) as u16 } else { 0 };
        let parties = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(haut_activite),
            Constraint::Length(haut_bas),
            Constraint::Length(haut_menu),
            Constraint::Length(1),
        ])
        .split(zone);

        // --- la conversation
        let z = parties[0];
        let larg_texte = (z.width as usize).saturating_sub(2);
        let tout = self.montrer_reflexion;
        let mut hauteurs = 0usize;
        for e in &mut self.blocs {
            let vivant = matches!(&e.bloc, Bloc::Reflexion { secondes: None, .. });
            let bon = e.cache.as_ref().is_some_and(|(w, t, _)| *w == larg_texte && *t == tout);
            if !bon || vivant {
                e.cache = Some((larg_texte, tout, Self::lignes_bloc(&e.bloc, larg_texte, tout)));
            }
            hauteurs += e.cache.as_ref().map(|c| c.2.len()).unwrap_or(0);
        }
        let accueil = self.lignes_accueil(larg_texte);
        let total = accueil.len() + hauteurs;
        let visible = z.height as usize;
        self.defilement = self.defilement.min(total.saturating_sub(visible));
        let debut = total.saturating_sub(visible + self.defilement);
        let mut lignes: Vec<Line<'static>> = Vec::with_capacity(visible);
        let mut pos = 0usize;
        let sources = std::iter::once(&accueil).chain(self.blocs.iter().filter_map(|e| e.cache.as_ref().map(|c| &c.2)));
        for source in sources {
            let fin = pos + source.len();
            if fin > debut && lignes.len() < visible {
                for l in source.iter().skip(debut.saturating_sub(pos)) {
                    if lignes.len() >= visible {
                        break;
                    }
                    lignes.push(l.clone());
                }
            }
            pos = fin;
        }
        f.render_widget(Paragraph::new(lignes), Rect { x: z.x + 1, y: z.y, width: z.width.saturating_sub(2), height: z.height });
        if self.defilement > 0 {
            let t = t!(" ↓ {n} lignes plus bas · Ctrl+Fin pour revenir ", n = self.defilement);
            let w = largeur(&t) as u16;
            if z.width > w + 2 && z.height > 0 {
                f.render_widget(
                    Paragraph::new(Span::styled(t, Style::default().fg(FOND).bg(GRIS))),
                    Rect { x: z.x + z.width - w - 1, y: z.y + z.height - 1, width: w, height: 1 },
                );
            }
        }

        // --- l'activité
        if self.occupe {
            let roue = ROUE[(self.image as usize / 2) % ROUE.len()];
            let s = self.debut_tour.elapsed().as_secs();
            let mut spans = vec![
                Span::styled(format!(" {roue} "), st(ACCENT)),
                Span::styled(tronquer(&self.activite, larg.saturating_sub(48).max(16)), st(TEXTE)),
                Span::styled(format!("  {}", t!("{s} s", s = s)), st(GRIS)),
            ];
            if let Some(v) = self.vitesse {
                spans.push(Span::styled(format!(" · {}", t!("{v} jetons/s", v = format!("{v:.0}"))), st(GRIS)));
            }
            spans.push(Span::styled(t!(" · Échap pour interrompre"), st(SOMBRE)));
            let mut l = vec![Line::from(spans)];
            for t in self.file.iter().take(3) {
                l.push(Line::from(Span::styled(
                    t!("   ↳ à suivre : {texte}", texte = tronquer(&t.replace('\n', " "), larg.saturating_sub(18))),
                    st(SOMBRE),
                )));
            }
            f.render_widget(Paragraph::new(l), parties[1]);
        }

        // --- la saisie ou la demande d'accord
        let z = parties[2];
        let mode = self.mode();
        let (titre, couleur) = match &self.accord {
            Some(_) => (t!(" Votre accord est demandé "), JAUNE),
            None => ("", if mode == Mode::Normal { SOMBRE } else { couleur_mode(mode) }),
        };
        let cadre = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(st(couleur))
            .title(Span::styled(titre, gras(couleur)))
            .style(Style::default().bg(FOND));
        let dedans = cadre.inner(z);
        f.render_widget(Clear, z);
        f.render_widget(cadre, z);
        let saut = match curseur {
            Some((_, rang)) => (rang + 1).saturating_sub(dedans.height as usize),
            None => 0,
        };
        f.render_widget(
            Paragraph::new(bas).scroll((saut as u16, 0)),
            Rect { x: dedans.x + 1, y: dedans.y, width: dedans.width.saturating_sub(2), height: dedans.height },
        );
        if let Some((col, rang)) = curseur {
            let y = dedans.y + rang.saturating_sub(saut) as u16;
            let x = dedans.x + 1 + col as u16;
            if x < dedans.x + dedans.width && y < dedans.y + dedans.height {
                f.set_cursor_position((x, y));
            }
        }

        // --- le menu des commandes
        if haut_menu > 0 {
            let choisi = self.choix_menu.min(menu.len() - 1);
            let premier = (choisi + 1).saturating_sub(haut_menu as usize);
            let l: Vec<Line<'static>> = menu
                .iter()
                .enumerate()
                .skip(premier)
                .take(haut_menu as usize)
                .map(|(i, (c, d))| {
                    let actif = i == choisi;
                    Line::from(vec![
                        Span::styled(format!(" {} {c:<13}", if actif { "›" } else { " " }), if actif { gras(ACCENT) } else { st(TEXTE) }),
                        Span::styled(crate::langue::tr(*d).to_string(), st(GRIS)),
                    ])
                })
                .collect();
            f.render_widget(Paragraph::new(l), parties[3]);
        }

        // --- la barre d'état
        let z = parties[4];
        let gauche = match &self.note {
            Some((t, quand)) if quand.elapsed() < Duration::from_secs(2) => vec![Span::styled(format!(" {t}"), st(JAUNE))],
            _ => vec![
                Span::styled(format!(" ⏵ {}", mode.nom()), st(couleur_mode(mode))),
                Span::styled(t!("  (Maj+Tab pour changer)"), st(SOMBRE)),
            ],
        };
        let memoire = match self.usage {
            Some(u) => t!("mémoire {n} %", n = (u.prompt + u.reponse) * 100 / self.cfg.max_context.max(1)),
            None => t!("mémoire 0 %").to_string(),
        };
        let droite = t!("{modele} · réflexion {effort} · {memoire} ", memoire = memoire, effort = self.cfg.effort, modele = self.cfg.nom_affiche);
        let wg: usize = gauche.iter().map(|s| largeur(&s.content)).sum();
        let wd = largeur(&droite);
        let mut spans = gauche;
        if wg + wd < z.width as usize {
            spans.push(Span::raw(" ".repeat(z.width as usize - wg - wd)));
            spans.push(Span::styled(droite, st(GRIS)));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), z);
    }
}
