# Atelier

**A local coding assistant with its own window, running on your own model. Nothing leaves your computer.**

Atelier is a desktop app for Windows, written in Rust. You pick a folder, type what you want, and a model running
on your own graphics card reads, edits and runs your code. Every file change is shown in red and green, and
anything that writes a file, runs a command or goes on the web asks for your approval first.

The interface is in French for now. Other languages and a one-step installer are being added.
English speakers: the model answers in the language you write in.

![La fenêtre d'Atelier](docs/apercu.png)

---

## En bref

Atelier est un assistant de programmation local, dans sa propre fenêtre, branché sur un modèle qui tourne sur
votre ordinateur. Rien ne sort de la machine, sauf quand le modèle demande à lire une page web et que vous dites oui.

- **Local** : le modèle tourne chez vous, vos conversations restent sur votre disque.
- **Autonome** : à l'ouverture, Atelier lance lui-même le moteur du modèle ; à la fermeture, il l'arrête et rend
  la carte graphique.
- **Sous votre contrôle** : lire est libre ; écrire, lancer une commande ou aller sur le web demande votre accord.
  Avant chaque écriture l'ancien contenu est gardé, et `/annuler` le remet.
- **Lisible** : chaque modification de fichier est montrée en rouge et vert, la réflexion du modèle est repliée
  et s'ouvre d'un clic.

## État du projet

Première version (0.1.0), essayée sur un seul ordinateur : Windows 11, carte graphique AMD, moteur
[Strata](https://github.com/Niko1221/Strata) 0.2.28 et un modèle Qwen4. Elle n'a pas été essayée avec d'autres
moteurs ni sur d'autres systèmes. L'interface est en français.

## Ce qu'il faut

1. **Windows 10 ou 11.**
2. **Un moteur de modèle.** Atelier est fait pour [Strata](https://github.com/Niko1221/Strata), qui sert le modèle
   sur votre ordinateur. Suivez son mode d'emploi pour l'installer.
3. **Un modèle.** Celui utilisé pendant la mise au point est une variante de Qwen4-35B-A3B, publiée par son auteur
   sur Hugging Face : [SC117/Qwen4-35B-A3B-abliterated-UD-GGUF](https://huggingface.co/SC117/Qwen4-35B-A3B-abliterated-UD-GGUF)
   (environ 20 Go, il faut une carte graphique de 24 Go pour cette taille). Le modèle n'est pas dans ce dépôt :
   il appartient à son auteur et se télécharge chez lui, sous sa licence. Tout modèle que Strata sait servir convient.
4. **Rust**, pour construire le programme : <https://rustup.rs>.

## Installer

```powershell
git clone https://github.com/neuralartjourney/atelier.git
```

```powershell
cd atelier
```

```powershell
cargo build --release
```

Le programme est alors dans `target\release\atelier.exe`.

Dites ensuite à Atelier où se trouve le réglage de votre moteur. Créez le fichier
`%USERPROFILE%\.atelier\settings.json` avec le chemin du réglage que Strata a écrit pour votre modèle :

```json
{
  "strata_config": "C:\\chemin\\vers\\strata-mon-modele.json"
}
```

Atelier y lit le port, le nom du modèle, le niveau de réflexion et l'endroit où se trouve le moteur.

## Lancer

1. Ouvrir `atelier.exe`. Inutile de lancer le moteur avant : Atelier le fait.
2. Choisir le dossier sur lequel travailler : « Changer de dossier… » à droite. Il est retenu pour la fois suivante.
3. Écrire la demande en bas, puis Entrée. Si le modèle se charge encore, elle part dès qu'il est prêt.

Le chargement du modèle prend de quelques dizaines de secondes à trois minutes.

## La fenêtre

- **À gauche** : « Nouvelle conversation », les conversations enregistrées du dossier, les autres dossiers déjà
  utilisés, et tout en bas l'état du moteur avec son bouton.
- **Au centre** : la discussion. Les réponses, la réflexion du modèle, ses actions et les fichiers modifiés.
  Quand votre accord est demandé, une carte apparaît au-dessus de la zone de saisie avec « Oui » et « Non ».
- **En bas** : la zone de saisie (Entrée envoie, Maj+Entrée va à la ligne, « / » montre les commandes, « + » joint
  une image), puis le niveau de réflexion et le mode d'accord.
- **À droite** : le dossier de travail, les fichiers de consignes, le moteur, la mémoire du modèle utilisée,
  les étapes du travail en cours et les fichiers modifiés.

Échap interrompt le travail en cours, ou répond « Non » à une demande d'accord.

`atelier --terminal` ouvre le même assistant en mode texte dans un terminal.

## Le moteur du modèle

- Si un moteur tourne déjà, Atelier s'y branche, n'en lance pas un second et ne l'arrête pas en se fermant.
- Si un programme de votre liste « busy_processes » est ouvert (un jeu, par exemple), le moteur n'est pas lancé :
  fermez-le, puis `/demarrer`.
- `/arreter` libère la carte graphique sans fermer Atelier ; `/demarrer` relance le moteur ; `/etat` dit où il en est.
- Si Atelier est fermé brutalement, Windows arrête quand même le moteur.
- `--no-engine` : ne rien lancer, se brancher seulement sur un serveur déjà là
  (`atelier --no-engine --base-url http://127.0.0.1:8181`). Le serveur doit répondre à `/health` et à
  `/v1/chat/completions`.

Ce que le moteur écrit pendant son démarrage est gardé dans `%USERPROFILE%\.atelier\moteur.log`.

## Ce que l'assistant sait faire

- lire, créer et modifier des fichiers ;
- chercher des fichiers et du texte dans un projet ;
- lancer des commandes PowerShell (construire, tester, git) ;
- tenir une liste d'étapes, confier une exploration à un assistant secondaire ;
- lire une page web dont il connaît l'adresse ;
- regarder une image : écrire son chemin dans le message.

## Votre accord

| Mode | Ce que l'assistant fait sans demander |
|---|---|
| accord demandé | lire et chercher |
| modifications acceptées | en plus, modifier les fichiers du dossier de travail |
| plan (lecture seule) | rien d'autre que lire : il propose un plan |
| sans question | ce qui est permis d'avance ; le reste est refusé sans vous déranger |
| tout autorisé | tout (option `--dangerously-skip-permissions`, à vos risques) |

## Commandes

`/aide` les liste. Les principales : `/nouveau`, `/reprendre`, `/compacter`, `/effort off|low|high|xhigh`,
`/mode`, `/contexte`, `/annuler`, `/etat`, `/demarrer`, `/arreter`, `/dossier`, `/quitter`.

Raccourcis : `!commande` lance vous-même une commande ; `# consigne` la note dans `ATELIER.md` pour les prochaines
conversations.

## Limites et réglages

- une commande a 2 minutes par défaut et 10 minutes au plus ;
- le modèle reçoit au plus 30000 caractères de la sortie d'une commande ; le reste est gardé dans un fichier ;
- un fichier de plus de 262144 octets se lit par morceaux ; une lecture renvoie au plus 25000 jetons ;
- la liste de fichiers s'arrête à 100, la recherche à 250 résultats (0 pour tous) ;
- la conversation est résumée d'office quand elle approche de la mémoire du modèle
  (mémoire − 20000 − 13000 jetons).

Réglages, dans `%USERPROFILE%\.atelier\settings.json` ou `.atelier\settings.json` dans un projet :
`strata_config`, `base_url`, `model`, `effort`, `mode`, `max_tokens`, `permissions` (`allow` et `deny`, par exemple
`"Shell(git status*)"`), `auto_engine`, `engine_command`, `engine_cwd`, `busy_processes`,
`shell_default_timeout_ms`, `shell_max_timeout_ms`, `shell_output_max`, `autocompact_pct`.

La variable `ATELIER_STRATA_CONFIG` peut aussi désigner le réglage de Strata.

## Sans écran

`atelier -p "votre demande"` répond puis quitte (code 0, ou 1 en cas d'erreur).
`--output-format json` ou `stream-json` donne une sortie lisible par un autre programme.
`atelier --help` liste toutes les options.

## Où sont rangées les données

- conversations : `%USERPROFILE%\.atelier\sessions\`
- historiques complets après un résumé : `%USERPROFILE%\.atelier\archives\`
- sorties de commandes trop longues : `%USERPROFILE%\.atelier\sorties\`
- consignes lues au début de chaque conversation : `%USERPROFILE%\.atelier\ATELIER.md`, puis `ATELIER.md`,
  `AGENTS.md` et `CLAUDE.md` du projet.

## Essais

`cargo test` lance les essais automatiques. Ils utilisent un faux serveur et un faux moteur : le vrai moteur n'est
jamais lancé. Deux essais ouvrent la fenêtre une ou deux secondes pour la photographier.

## Licence

Le code d'Atelier est sous licence MIT (voir `LICENSE`). Strata et les modèles ont leurs propres licences, chez
leurs auteurs.
