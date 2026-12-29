# Atelier

**Un assistant de programmation local, dans sa propre fenêtre, branché sur votre propre modèle. Rien ne sort de
votre ordinateur.**

[English](README.md)

Atelier est une application pour Windows, écrite en Rust. Vous choisissez un dossier, vous écrivez ce que vous
voulez, et un modèle qui tourne sur votre carte graphique lit, modifie et lance votre code. Chaque modification de
fichier est montrée en rouge et vert, et tout ce qui écrit un fichier, lance une commande ou va sur le web demande
d'abord votre accord.

![La fenêtre d'Atelier](docs/apercu.fr.png)

- **Local.** Le modèle tourne chez vous, vos conversations restent sur votre disque. Rien ne sort, sauf quand le
  modèle demande à lire une page web et que vous dites oui, ou quand vous naviguez dans le navigateur intégré.
- **Autonome.** À l'ouverture, Atelier lance lui-même le moteur du modèle ; à la fermeture, il l'arrête et rend la
  carte graphique. Une coche, en bas à gauche, permet de ne pas le lancer à l'ouverture.
- **Sous votre contrôle.** Lire est libre ; écrire, lancer une commande ou aller sur le web demande votre accord.
  Avant chaque écriture l'ancien contenu est gardé, et `/annuler` le remet.
- **Revenir en arrière, changer de modèle.** « ↶ revenir ici » sous un de vos messages (ou `/rembobiner`) ramène la
  conversation juste avant lui et le remet dans la zone de saisie ; la version complète reste dans la liste. La
  liste des modèles en bas (ou `/modele`) passe à un autre modèle installé dans Strata, en gardant la conversation.
- **Télécharger un modèle en un clic.** Dans cette même liste, « Télécharger un modèle… » ouvre une fenêtre avec les
  modèles essayés avec Atelier (le fichier `catalogue.json` de ce dépôt), puis tous ceux que votre Strata sait
  installer (plus de 80 tailles avec Strata 0.2.40), avec leur poids, s'ils conviennent à votre PC, et une recherche.
  Strata télécharge et prépare lui-même ceux de sa liste. S'il est trop ancien pour un modèle, un bouton le met à jour,
  que vous ayez le terminal de Strata ou son application (un Strata décompressé à la main se met à jour depuis sa
  page). Un clic sur un modèle essayé le télécharge chez son
  auteur (le téléchargement reprend après une coupure), vérifie l'empreinte de chaque fichier, puis le fait préparer
  par Strata : il apparaît ensuite parmi les modèles installés. Un modèle trop gros pour la carte graphique, la
  mémoire vive ou le disque, ou qui demande un Strata plus récent, dit pourquoi il ne peut pas être installé. Il faut
  Strata déjà installé, même sans aucun modèle ; s'il n'est pas trouvé, la fenêtre permet de montrer son dossier. Rien
  n'est demandé au réseau sans ce clic. Les modèles vont dans le dossier où Strata garde les siens ; « Changer de
  dossier… », au même endroit, en choisit un autre pour les prochains (réglage `models_dir`).
  Un clic droit sur une conversation de la liste (ou `/supprimer`) la met à la corbeille d'Atelier
  (`.atelier\corbeille`), d'où on peut la remettre.
- **Dans votre langue.** L'interface suit la langue de Windows : français, anglais, espagnol, portugais, italien,
  allemand, néerlandais, polonais, russe, ukrainien, turc, chinois, japonais et coréen. Ajouter une langue, c'est
  un fichier JSON (voir [Les langues](#les-langues)).

## Installer

Ouvrez PowerShell et collez :

```powershell
irm https://raw.githubusercontent.com/neuralartjourney/atelier/main/installer.ps1 | iex
```

L'installateur fait trois choses, et dit ce qu'il fait dans votre langue :

1. il télécharge `atelier.exe` depuis la [dernière version](https://github.com/neuralartjourney/atelier/releases/latest),
   vérifie son empreinte et ajoute un raccourci « Atelier » au menu Démarrer ;
2. il cherche [Strata](https://github.com/Niko1221/Strata), le moteur qui fait tourner le modèle sur votre carte
   graphique, et propose de lancer l'installateur officiel de Strata s'il manque ;
3. il liste les modèles que Strata a installés et branche Atelier sur celui que vous choisissez.

Rien n'est installé en dehors de votre compte, et aucun droit d'administrateur n'est demandé. Le programme n'est
pas signé : Windows peut afficher un avertissement à la première ouverture.

Si Strata n'a pas encore de modèle, l'installateur vous le dit : ouvrez un nouveau terminal, tapez `strata launch`,
laissez Strata vous guider pour télécharger un modèle, puis relancez l'installateur.

### Avec un assistant IA

Si vous utilisez un assistant IA qui peut lancer des commandes sur votre ordinateur (Claude Code, Codex, Copilot,
Cursor...), copiez-lui ce texte :

```text
Installe-moi Atelier sur ce PC Windows : https://github.com/neuralartjourney/atelier
Suis la partie « Installer » de son mode d'emploi (README.fr.md), étape par étape :
1. Regarde d'abord mon PC et dis-moi ce que tu trouves : la version de Windows, la carte graphique et sa mémoire
   (Get-CimInstance Win32_VideoController), la mémoire vive et la place libre sur les disques.
2. Lis le script d'installation, puis lance-le dans PowerShell avec mon compte normal (jamais en administrateur) :
   irm https://raw.githubusercontent.com/neuralartjourney/atelier/main/installer.ps1 | iex
3. Atelier a besoin de Strata (https://github.com/Niko1221/Strata), le moteur qui fait tourner le modèle sur la
   carte graphique. S'il manque, l'installateur propose l'installateur officiel de Strata : demande-moi avant
   d'accepter.
4. Si Strata n'a pas encore de modèle : lance `strata launch` et aide-moi à choisir un modèle qui tient dans la
   mémoire de ma carte graphique. Dis-moi sa taille de téléchargement et demande-moi avant de le télécharger. Puis
   relance l'installateur d'Atelier.
5. Ouvre Atelier depuis le menu Démarrer et vérifie que le modèle se charge (le moteur indique « prêt », en bas à
   gauche).
Règles : demande-moi avant toute installation, tout téléchargement de plus de 1 Go et tout ce qui demande les
droits d'administrateur. Ne touche pas à mes réglages de sécurité. Si une étape échoue, montre-moi l'erreur et
change quelque chose avant de réessayer. Explique ce que tu fais avec des mots simples, en français.
```

### Ce qu'il faut

- **Windows 10 ou 11.**
- **Une carte graphique que Strata sait utiliser** (cartes NVIDIA ou AMD récentes ; le mode d'emploi de Strata en
  donne la liste et la mémoire qu'il faut pour chaque modèle).
- **Un modèle.** Tout modèle que Strata sait servir convient. Celui conseillé est **Swift Qwen4**, une variante de
  Qwen4-35B-A3B :
  [ukisai/Swift-Qwen4-35B-A3B-GSQ-RCO-GGUF](https://huggingface.co/ukisai/Swift-Qwen4-35B-A3B-GSQ-RCO-GGUF).
  Il demande **Strata 0.2.31 ou plus récent**. Il en existe aussi une version non censurée,
  [SC117/Swift-Qwen4-35B-A3B-abliterated-GSQ-RCO-GGUF](https://huggingface.co/SC117/Swift-Qwen4-35B-A3B-abliterated-GSQ-RCO-GGUF),
  essayée ici en taille IQ3_S sur une carte de 24 Go (environ 39 Go à télécharger, fichiers d'accompagnement compris).
  Autre modèle non censuré essayé ici, plus gros :
  [CreeJee/Concise-NemoChonk-Nano-95B-A7B-Derisked-Strata](https://huggingface.co/CreeJee/Concise-NemoChonk-Nano-95B-A7B-Derisked-Strata)
  en taille Compact (environ 41 Go à télécharger avec ses fichiers d'accompagnement). Il demande
  **Strata 0.2.36.1 ou plus récent** et n'existe qu'au format `.strata`. Sur une carte de 24 Go avec 64 Go de
  mémoire vive : chargé en une minute environ, 65 à 75 jetons par seconde, appels d'outils et lecture d'images.
  Un troisième, plus léger :
  [Kujirachan/Muse-Glimmer-1.5-30B-CHiPS-Abliterated-GGUF](https://huggingface.co/Kujirachan/Muse-Glimmer-1.5-30B-CHiPS-Abliterated-GGUF)
  en taille UD-IQ4_XS (environ 18 Go à télécharger avec ses fichiers d'accompagnement). Il demande **Strata 0.2.40 ou
  plus récent**. Sur la même carte : chargé en 25 secondes environ, 60 à 80 jetons par seconde, appels d'outils et
  lecture d'images (avec Atelier 0.3.8 ou plus récent). Les modèles ne sont pas dans ce dépôt : ils appartiennent à leurs auteurs et se téléchargent chez eux, sous leur
  propre licence.

### À la main

Téléchargez `atelier.exe` dans les [versions](https://github.com/neuralartjourney/atelier/releases/latest), ou
construisez-le (`cargo build --release`, avec [Rust](https://rustup.rs)). Dites ensuite à Atelier où se trouve le
réglage du moteur, dans `%USERPROFILE%\.atelier\settings.json` :

```json
{
  "strata_config": "C:\\chemin\\vers\\strata-mon-modele.json"
}
```

`strata models list --installed` montre le fichier de réglage de chaque modèle installé.

## Utiliser

1. Ouvrir Atelier. Inutile de lancer le moteur avant.
2. Choisir le dossier sur lequel travailler : « Changer de dossier… » à droite. Il est retenu pour la fois suivante.
3. Écrire la demande en bas, puis Entrée. Si le modèle se charge encore, elle part dès qu'il est prêt (le
   chargement prend de quelques dizaines de secondes à trois minutes).

Échap interrompt le travail en cours, ou répond « Non » à une demande d'accord. Taper `/` montre les commandes ;
`/aide` les liste toutes. `atelier --terminal` ouvre le même assistant en mode texte dans un terminal, et
`atelier -p "votre demande"` répond puis quitte, pour les scripts.

| Mode d'accord | Ce que l'assistant fait sans demander |
|---|---|
| accord demandé | lire et chercher |
| modifications acceptées | en plus, modifier les fichiers du dossier de travail |
| plan (lecture seule) | rien d'autre que lire : il propose un plan |
| sans question | ce qui est permis d'avance ; le reste est refusé sans vous déranger |
| tout autorisé | tout (`--dangerously-skip-permissions`, à vos risques) |

## LM Studio ou Ollama à la place de Strata (facultatif)

Atelier peut aussi utiliser un modèle qui tourne dans LM Studio ou Ollama. Ouvrez le programme et chargez un modèle
(dans LM Studio : onglet « Developer », puis « Start server »). Dans Atelier, ouvrez le menu du modèle (en bas à
droite) et cliquez sur **Chercher les modèles de LM Studio et d'Ollama**, ou tapez `/externe`. Choisissez un modèle :
la conversation continue avec lui, et le choix est gardé pour la prochaine fois. Atelier ne lance alors plus de moteur
(celui de Strata qu'il avait lancé est arrêté, pour libérer la carte graphique). Pour revenir à Strata, choisissez un
de ses modèles dans le même menu.

Dans Ollama, réglez la longueur du contexte à 32k au moins dans ses réglages, sinon il oublie le début de la
conversation.

Atelier peut aussi lancer lui-même un autre moteur, sans ouvrir LM Studio : mettez un fichier `.json` par modèle dans
`%USERPROFILE%\.atelier\modeles\`. Le modèle apparaît alors dans le menu du modèle, et Atelier lance et arrête son
moteur comme il le fait pour Strata. Exemple avec `llama-server` de llama.cpp :

```json
{
  "display_name": "Mon modèle",
  "model_name": "mon-modele",
  "port": 8181,
  "max_context": 65536,
  "engine_command": ["C:\\llama.cpp\\llama-server.exe", "--device", "Vulkan0", "--parallel", "1",
                     "-m", "C:\\modeles\\mon-modele.gguf",
                     "--host", "127.0.0.1", "--port", "8181", "--n-gpu-layers", "999",
                     "--ctx-size", "65536", "--jinja", "--reasoning-format", "deepseek"]
}
```

Gardez le même port que votre modèle Strata (8181 par défaut) : un seul modèle tourne à la fois.

Quel `llama-server` : prenez la version pour votre carte dans les
[versions de llama.cpp](https://github.com/ggml-org/llama.cpp/releases) : **CUDA** pour NVIDIA, **Vulkan** (ou HIP)
pour AMD. Vérifiez `--device` avec `llama-server --list-devices` : si le processeur a sa propre puce graphique, la
version Vulkan la voit aussi et, sans `--device`, répartit le modèle sur les deux ; il tourne alors plusieurs fois plus
lentement (mesuré ici : 4,7 au lieu des 30 jetons par seconde attendus). Avec la version CUDA, écrivez `CUDA0`, ou
retirez `--device`. `--parallel 1` garde la mémoire pour une seule conversation au lieu de quatre.

## La dictée (facultatif)

Cliquez sur le micro à côté du « + », sous la zone de saisie, ou appuyez sur F2, et parlez : le texte s'écrit dans la
zone de saisie pendant que vous parlez, à la suite de ce qui y était déjà. Un nouveau clic (ou F2) termine ; Échap
annule et laisse ce que vous aviez tapé. La reconnaissance se fait sur votre ordinateur, par le processeur (la carte
graphique reste au modèle) ; rien n'est envoyé nulle part. Sous Windows seulement pour l'instant.

Il faut deux fichiers de whisper.cpp, qui ne font pas partie d'Atelier. Mettez-les dans `%USERPROFILE%\.atelier\voix\` :

- `parakeet-cli.exe` (avec les DLL qui l'accompagnent), dans `whisper-bin-x64.zip` des
  [versions de whisper.cpp](https://github.com/ggml-org/whisper.cpp/releases) (b5907 ou plus récente) ;
- le modèle `ggml-parakeet-tdt-0.6b-v3-q8_0.bin` (638 Mo, licence MIT) sur
  [ggml-org/parakeet-GGUF](https://huggingface.co/ggml-org/parakeet-GGUF). Il reconnaît seul le français, l'anglais
  et d'autres langues européennes.

`whisper-cli.exe` avec un modèle Whisper marche aussi, plus lentement. Les réglages `voice_exe`, `voice_model` et
`voice_language` (Whisper seulement : `fr`, `en`… ou `auto`) permettent de les mettre ailleurs.

## Le navigateur intégré

Le bouton « 🌐 Navigateur », en haut de la fenêtre (ou Ctrl+B), ouvre une page web à côté de la conversation. Vous y
naviguez normalement, et le modèle peut se servir de la même page : ouvrir une adresse, la lire, cliquer, remplir un
formulaire, la prendre en photo. C'est aussi pratique pour essayer une page qu'il vient d'écrire (`index.html` dans
votre projet).

- Lire un site demande votre accord une fois par site. Cliquer et écrire est un accord à part, toujours demandé, même
  en mode « tout autoriser ». « Oui, et ne plus demander » retient ce site pour la session
  (`Browser(domaine:exemple.fr)` et `BrowserAct(domaine:exemple.fr)` dans le réglage `permissions` le font pour de
  bon). Les fichiers de votre dossier de travail s'ouvrent sans demander ; une page ouverte par le modèle ne peut pas
  montrer de fichiers d'ailleurs.
- Le modèle ne lit ni ne remplit jamais un champ de mot de passe : vous tapez les vôtres vous-même. Si vous ouvrez un
  compte sur un site, le modèle peut ensuite lire ce que ce site vous montre, une fois le site autorisé.
- La page tourne dans WebView2, le moteur d'Edge fourni avec Windows, avec son propre profil
  (`%USERPROFILE%\.atelier\navigateur`) : les comptes ouverts dans votre navigateur habituel n'y sont pas. Des mots
  tapés dans la barre d'adresse sont cherchés sur DuckDuckGo.
- Il ne marche que dans la fenêtre (pas avec `--terminal` ni `-p`). Pour l'enlever, mettez `"browser": false` dans
  `settings.json`.

## Voir et utiliser l'écran (facultatif, expérimental)

Atelier peut laisser le modèle regarder votre écran et se servir de la souris et du clavier, pour ce qui ne se
fait pas en ligne de commande : il photographie l'écran, clique à un point de l'image et tape au clavier. C'est
éteint par défaut. Pour l'allumer, lancez Atelier avec `--screen` ou mettez `"screen_control": true` dans les réglages.

- Chaque geste demande votre accord, même en mode « tout autoriser », et la demande dit quelle fenêtre il vise.
  « Oui, et ne plus demander » retient un programme pour la session (`Screen(notepad.exe)` dans le réglage
  `permissions` le fait pour de bon). Les touches qui font sortir du programme (touche Windows, Alt+Tab) sont
  toujours montrées, et la frappe s'arrête si une autre fenêtre passe devant.
- Le modèle ne peut jamais cliquer ni taper dans la fenêtre d'Atelier : il ne peut donc pas répondre à ses propres
  demandes d'accord.
- Cela ne marche que dans la fenêtre (pas avec `--terminal` ni `-p`), sur l'écran principal.
- Une capture montre au modèle tout ce qui est à l'écran, et le titre des fenêtres ouvertes. Elle reste sur votre
  ordinateur tant que le modèle y tourne ; si vous avez réglé `base_url` vers un autre ordinateur, elle y est
  envoyée, comme le reste de la conversation.
- Le résultat dépend du modèle : il lui faut un modèle qui lit les images, et un modèle local peut manquer les
  petites cibles. Photographier une seule fenêtre (`window`) lui donne une image plus nette que tout l'écran.

## Créer des images (facultatif)

Atelier peut faire créer des images au modèle : vous écrivez « fais-moi une image de… », il rédige la description,
vous donnez votre accord, et l'image apparaît dans la conversation. Elle est rangée en PNG dans le dossier `images`
de votre projet. Tout se passe sur votre ordinateur.

Atelier ne dessine pas lui-même : il pilote [ComfyUI](https://github.com/comfyanonymous/ComfyUI), que vous installez
vous-même avec au moins un modèle d'images (carte AMD ou NVIDIA, selon la version de ComfyUI choisie). Indiquez
ensuite dans `%USERPROFILE%\.atelier\settings.json` comment le lancer :

```json
{
  "image_engine_command": ["C:\\ComfyUI\\python_embeded\\python.exe", "-s", "ComfyUI\\main.py", "--disable-auto-launch"],
  "image_engine_cwd": "C:\\ComfyUI",
  "image_checkpoint": "flux1-schnell-fp8.safetensors",
  "image_steps": 4,
  "image_cfg": 1
}
```

- `image_engine_command` et `image_engine_cwd` : la commande qui lance ComfyUI et son dossier. Atelier le lance au
  moment de créer une image, puis l'arrête. Si vous préférez le lancer vous-même, mettez seulement
  `"image_engine_url": "http://127.0.0.1:8188"`.
- `image_checkpoint` : le modèle, tel qu'il est nommé dans `models/checkpoints` (sans ce réglage, le premier trouvé).
  `image_steps` et `image_cfg` dépendent du modèle : 4 et 1 pour Flux schnell, 20 et 7 (les valeurs par défaut) pour
  SDXL.
- `image_workflow` : pour un modèle qui ne tient pas dans un seul fichier, donnez votre propre graphe, exporté de
  ComfyUI au format « API ». Atelier y met la description, la taille et la graine là où vous écrivez `{{prompt}}`,
  `"{{width}}"`, `"{{height}}"` et `"{{seed}}"`. Le graphe doit finir par un nœud SaveImage.

À savoir :

- Le modèle de texte et le modèle d'images ne tiennent pas ensemble sur une carte graphique ordinaire. Atelier
  arrête donc le moteur de texte qu'il a lancé, crée l'image, puis le relance : comptez une minute de plus par image.
  Un moteur que vous avez lancé vous-même (Strata ouvert à part, LM Studio…) n'est pas arrêté.
- Chaque image demande votre accord ; « Oui, et ne plus demander » vaut pour la session (`GenerateImage` dans le
  réglage `permissions` le fait pour de bon).
- Si un programme de la liste `busy_processes` est ouvert (un jeu), aucune image n'est créée.
- Les licences des modèles d'images varient : certaines interdisent l'usage commercial. Lisez celle du vôtre.

## Créer des vidéos à partir d'une image (facultatif)

Le bouton « Créer une vidéo », à gauche, ouvre une page à part, qui n'a besoin d'aucun modèle de texte : choisissez une
image, écrivez ce qui doit bouger (ou rien, pour un mouvement léger), cliquez sur « Créer la vidéo ». Le film, un MP4 de
2 à 5 secondes sans son, apparaît sur la page et se lit d'un clic dans le volet du navigateur. Il est rangé dans votre
dossier Vidéos, sous `Atelier` ; la page permet d'en choisir un autre. Rien ne sort de votre ordinateur.

Vous pouvez aussi le demander dans une conversation : joignez une image, dites ce qui doit bouger, donnez votre accord.
Le film va alors dans le dossier `videos` de votre projet, et la page le montre avec les autres.

La première fois, la page propose d'installer ce qu'il faut, d'un clic :
[ComfyUI](https://github.com/Comfy-Org/ComfyUI), le logiciel gratuit qui fabrique les films (licence GPL-3), et un modèle
[Wan 2.2](https://github.com/Wan-Video/Wan2.2) (licence Apache 2.0). Tout vient des pages officielles de ComfyUI, sur GitHub
et Hugging Face, et chaque fichier est vérifié. Vous choisissez le dossier et le modèle :

| | Wan 2.2 14B, le meilleur | Wan 2.2 5B, plus petit |
|---|---|---|
| À télécharger, ComfyUI compris | 37 Go | 18 Go |
| Place libre à prévoir | 47 Go | 28 Go |
| Carte graphique | essayé avec 24 Go, et 64 Go de mémoire vive | 8 Go ou plus, d'après ComfyUI |

- Il faut Windows, et une carte NVIDIA, une Radeon RX 7000 ou plus récente, ou une Intel Arc. L'installation a été essayée
  avec une carte AMD ; pour NVIDIA et Intel, Atelier prend la version officielle de ComfyUI prévue pour elles.
- Vous pouvez arrêter, ou fermer Atelier : l'installation reprend où elle en était. Un essai de la carte graphique a lieu
  avant de prendre le modèle.
- Vous avez déjà ComfyUI ? Cliquez sur « J'ai déjà ComfyUI… » et montrez son dossier. Atelier n'en pose pas un second, et
  ne remplace aucun de vos fichiers : il ajoute ce qui manque dans `models`.

Pour tout faire vous-même : réglez ComfyUI comme ci-dessus, téléchargez les fichiers dans
[ce dépôt](https://huggingface.co/Comfy-Org/Wan-2.2/tree/main/split_files), et rangez-les dans son dossier `models` :

| Dossier de `models` | Wan 2.2 14B (35 Go) | Wan 2.2 5B (17 Go) |
|---|---|---|
| `diffusion_models` | `wan2.2_i2v_high_noise_14B_fp8_scaled` et `wan2.2_i2v_low_noise_14B_fp8_scaled` | `wan2.2_ti2v_5B_fp16` |
| `loras` | `wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise` et `…_low_noise` (cinq fois moins d'étapes) | |
| `vae` | `wan_2.1_vae` | `wan2.2_vae` |
| `text_encoders` | `umt5_xxl_fp8_e4m3fn_scaled` | `umt5_xxl_fp8_e4m3fn_scaled` |

Atelier trouve seul les modèles présents et prend le 14B s'il est là. Rien à régler, sauf si vous voulez changer :

- `video_quality` : le petit côté de la vidéo, en points (480 par défaut, de 240 à 1080). 720 est plus net et beaucoup
  plus lent.
- `video_model` : `"5B"` ou `"14B"`, pour imposer l'un des deux.
- `video_workflow` : votre propre graphe ComfyUI au format « API », pour un autre modèle. Il doit porter `{{prompt}}` et
  `{{image}}`, et peut porter `"{{width}}"`, `"{{height}}"`, `"{{frames}}"`, `"{{seconds}}"` et `"{{seed}}"`. Il finit
  par un nœud SaveVideo.

À savoir : sur une RX 7900 XTX, cinq secondes de film avec le 14B ont demandé neuf minutes, et deux secondes avec le 5B un
peu moins de trois. La carte est entièrement occupée pendant ce temps ; si un modèle de texte
tournait, il est arrêté puis relancé, comme pour une image. Une image sans texte ni menu donne un bien meilleur film :
les lettres fondent dès qu'elles bougent.

## Les langues

L'interface prend la langue de Windows. Pour en choisir une autre : `/langue en` dans l'appli, `--lang en` au
lancement, ou `"language": "en"` dans les réglages.

Le français est écrit dans le code ; chaque autre langue est un dictionnaire « texte français → traduction » dans
`langues/`. Pour ajouter ou corriger une langue, copiez `langues/gabarit.json` en `langues/xx.json` (ou en
`%USERPROFILE%\.atelier\langues\xx.json`, sans rien reconstruire), remplissez les traductions, et vérifiez votre
fichier avec `python outils/textes.py verifier`. Un texte sans traduction retombe sur l'anglais, puis sur le français.

Les traductions ont été écrites avec l'aide d'un modèle d'IA et n'ont pas toutes été relues par des personnes dont
c'est la langue : les corrections sont les bienvenues. Les textes donnés au modèle lui-même (ses consignes, la
description de ses outils) sont en français ou en anglais. Les écritures de droite à gauche (arabe, hébreu) ne sont
pas encore gérées par la fenêtre.

## État du projet

C'est un projet jeune, essayé sur un seul ordinateur : Windows 11, une carte graphique AMD, Strata 0.2.28 avec un
modèle Qwen4, et plus brièvement Strata 0.2.32 avec Swift Qwen4, Strata 0.2.36.1 avec NemoChonk Nano 95B, LM Studio et
`llama-server`. Les signalements de
défauts sont les bienvenus.

## Détails

- Le moteur : si un moteur tourne déjà, Atelier s'y branche, n'en lance pas un second et ne l'arrête pas en se
  fermant. `/arreter` libère la carte graphique sans fermer l'appli, `/demarrer` relance le moteur, `/etat` dit où
  il en est. Avec `--no-engine`, Atelier se branche seulement sur un serveur déjà là
  (`atelier --no-engine --base-url http://127.0.0.1:8181`) ; le serveur doit répondre à `/health` et à
  `/v1/chat/completions` (ou à `/v1/models`, comme LM Studio et Ollama). Si un programme de la liste `busy_processes` est ouvert (un jeu, par exemple), le moteur
  n'est pas lancé. Ce que le moteur écrit pendant son démarrage est gardé dans `%USERPROFILE%\.atelier\moteur.log`.
- Strata installé par « Strata Terminal » marche tel quel : Atelier prend son `python\python.exe`, et le dossier
  `current` qui suit ses mises à jour. Le serveur qu'Atelier lance lui-même n'écoute que sur cet ordinateur
  (`--host 127.0.0.1`).
- Clé d'accès : si le serveur de Strata en demande une (il répond 401), Atelier l'envoie en `Authorization: Bearer`.
  Il la prend, dans l'ordre, dans le réglage `api_key` d'Atelier, la variable `STRATA_API_KEY`, puis `api_key` (ou la
  première de `api_keys`) du réglage de Strata. `"api_key": "none"` dans les réglages d'Atelier veut dire : pas de clé.
- Travail sans arrêt : l'assistant va au bout de la demande sans demander s'il continue. Pour qu'il s'arrête et fasse
  le point toutes les N étapes avec des outils, mettez `"checkin_rounds": N` dans `settings.json` (0, par défaut :
  jamais). Vous pouvez aussi écrire pendant qu'il travaille : votre message est
  lu entre deux étapes, ou tout de suite avec « ⚡ Maintenant » (Ctrl+Entrée), qui coupe la réflexion en cours et
  reprend avec votre message, sans perdre le travail fait.
- Mise à jour : le bouton « Mise à jour », en haut à gauche de la fenêtre, cherche la dernière version publiée sur
  GitHub ; un second clic la télécharge, vérifie son empreinte SHA-256 et remplace le programme. L'ancienne version
  reste à côté (`atelier.exe.ancien`). À l'ouverture, Atelier regarde une fois sur GitHub s'il existe une version plus
  récente : le bouton clignote alors ; rien n'est téléchargé sans votre clic. Pour qu'il ne regarde pas tout seul,
  mettez `"update_check": false` dans `settings.json`.
- Coller : Ctrl+V d'une capture d'écran (ou de fichiers copiés dans l'Explorateur) la joint au message, comme un
  fichier déposé ; les images collées sont gardées dans `%USERPROFILE%\.atelier\collages\`.
- Limites : une commande a 2 minutes par défaut et 10 au plus ; le modèle reçoit au plus 30000 caractères de la
  sortie d'une commande (le reste est gardé dans un fichier) ; un fichier de plus de 262144 octets se lit par
  morceaux ; la liste de fichiers s'arrête à 100 et la recherche à 250 résultats ; la conversation est résumée
  d'office quand elle approche de la mémoire du modèle : les derniers échanges et la demande en cours restent tels quels.
- Lire hors du projet : l'assistant lit librement dans le dossier de travail. Pour un fichier ailleurs sur
  l'ordinateur ou sur un partage réseau, il demande votre accord (une fois par dossier si vous le voulez), sauf si
  vous avez écrit vous-même ce chemin dans votre message. Modifier `.git`, `.atelier`, `ATELIER.md` ou `AGENTS.md`
  demande toujours l'accord.
- Copies de sécurité : avant de remplacer ou de modifier un fichier, Atelier en garde une copie dans
  `%USERPROFILE%\.atelier\copies\`, pendant 30 jours. `/annuler` défait la dernière modification de la session.
- Commandes en fond : l'assistant peut lancer une commande longue (un serveur, une construction) sans l'attendre,
  puis lire sa sortie ou l'arrêter (outil `Background`). Elles s'arrêtent à la fermeture d'Atelier.
- Dans la fenêtre : Ctrl+F cherche dans la conversation, la flèche du haut rappelle vos derniers messages, « copier »
  copie une réponse ou un bloc de code, et la taille de la fenêtre est retenue.
- Avec LM Studio ou Ollama, Atelier lit la taille de mémoire du modèle chargé et s'il sait lire les images. Si ce
  n'est pas possible, il suppose 32768 jetons ; `external_max_context` et `external_vision` (vrai ou faux) dans
  `settings.json` permettent de le dire soi-même.
- Réglages, dans `%USERPROFILE%\.atelier\settings.json` ou `.atelier\settings.json` dans un projet :
  `strata_config`, `language`, `screen_control`, `base_url`, `model`, `effort`, `mode`, `max_tokens`, `permissions` (`allow` et
  `deny`, par exemple `"Shell(git status*)"`), `auto_engine`, `engine_command`, `engine_cwd`, `busy_processes`,
  `shell_default_timeout_ms`, `shell_max_timeout_ms`, `shell_output_max`, `autocompact_pct`.
- Les réglages d'un projet ne peuvent pas lui donner de droits : un dossier téléchargé pourrait en contenir. Ceux qui
  lancent un programme, changent l'adresse du serveur, pilotent l'écran, autorisent des actions (`allow`) ou retirent
  les demandes d'accord sont ignorés, et Atelier le dit. Pour un dossier sûr, ajoutez son chemin à `trusted_projects`
  dans vos propres réglages.
- Un refus (`deny`) vaut aussi pour chaque commande d'une suite (`a; b`), et un chemin accepte une étoile :
  `"Read(*.env)"`, `"Read(C:\\secret\\*)"`. C'est un garde-fou, pas une cloison étanche.
- Données : conversations dans `%USERPROFILE%\.atelier\sessions\`, historiques complets après un résumé dans
  `archives\`, sorties de commandes trop longues dans `sorties\`. Consignes lues au début de chaque conversation :
  `%USERPROFILE%\.atelier\ATELIER.md`, puis `ATELIER.md` et `AGENTS.md` du projet. Ceux d'un autre assistant (`CLAUDE.md`) ne sont jamais lus.
- Essais : `cargo test`. Ils utilisent un faux serveur et un faux moteur ; le vrai moteur n'est jamais lancé.

## Licence

Le code d'Atelier est sous licence MIT (voir `LICENSE`). Strata et les modèles ont leurs propres licences, chez
leurs auteurs.
