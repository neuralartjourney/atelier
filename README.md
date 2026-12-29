# Atelier

**A local coding assistant with its own window, running on your own model. Nothing leaves your computer.**

[Français](README.fr.md)

Atelier is a desktop app for Windows, written in Rust. You pick a folder, type what you want, and a model running
on your own graphics card reads, edits and runs your code. Every file change is shown in red and green, and
anything that writes a file, runs a command or goes on the web asks for your approval first.

![The Atelier window](docs/apercu.png)

- **Local.** The model runs on your machine; your conversations stay on your disk. Nothing goes out, except when
  the model asks to read a web page and you say yes, or when you browse in the built-in browser.
- **Self-contained.** When it opens, Atelier starts the model engine by itself; when it closes, it stops the
  engine and gives the graphics card back. A tick box, bottom left, lets you not start it on opening.
- **Under your control.** Reading is free; writing, running a command or going on the web needs your approval.
  The previous content of a file is kept before every change, and `/annuler` puts it back.
- **Go back, switch model.** "↶ go back here" under any of your messages (or `/rembobiner`) takes the
  conversation back to just before it and puts it in the input box again; the full version stays in the list. The
  model list at the bottom (or `/modele`) switches to another model Strata has installed, keeping the conversation.
- **Download a model in one click.** In that same list, "Download a model…" opens a window with the models tried with
  Atelier (the `catalogue.json` file of this repository), then all those your Strata can install (more than 80 sizes
  with Strata 0.2.40), with their weight, whether they suit your PC, and a search. Strata downloads and prepares the
  ones of its own list by itself. If it is too old for a model, a button updates it, whether you have Strata's
  terminal or its app (a Strata you unpacked yourself is updated from its page). A click on a tried model downloads it from its author
  (the download resumes after a cut), checks the checksum of every file, then has Strata prepare it: it then shows
  up among the installed models. A model too large for the graphics card, the memory or the disk, or one that needs
  a newer Strata, says why it cannot be installed. Strata must already be installed, even without any model; if it is
  not found, the window lets you show its folder. Nothing is asked from the network without that click. Models go to
  the folder where Strata keeps its own; "Change folder…", in the same place, picks another one for the next
  downloads (setting `models_dir`).
  A right-click on a conversation in the list (or `/supprimer`) moves it to Atelier's bin (`.atelier\corbeille`),
  from where it can be put back.
- **In your language.** The interface follows the language of Windows: English, French, Spanish, Portuguese,
  Italian, German, Dutch, Polish, Russian, Ukrainian, Turkish, Chinese, Japanese and Korean. Adding a language is
  one JSON file (see [Languages](#languages)).

## Install

Open PowerShell and paste:

```powershell
irm https://raw.githubusercontent.com/neuralartjourney/atelier/main/installer.ps1 | iex
```

The installer does three things, and tells you what it is doing in your language:

1. it downloads `atelier.exe` from the [latest release](https://github.com/neuralartjourney/atelier/releases/latest),
   checks its checksum, and adds an "Atelier" shortcut to the Start menu;
2. it looks for [Strata](https://github.com/Niko1221/Strata), the engine that runs the model on your graphics card,
   and offers to run Strata's official installer if it is missing;
3. it lists the models Strata has installed and connects Atelier to the one you choose.

Nothing is installed outside your user account, and no administrator rights are needed. The program is not signed:
Windows may show a warning the first time you open it.

If Strata has no model yet, the installer tells you: open a new terminal, type `strata launch`, let Strata guide
you through downloading a model, then run the installer again.

### With an AI assistant

If you use an AI assistant that can run commands on your computer (Claude Code, Codex, Copilot, Cursor...), copy
this into it:

```text
Install Atelier for me on this Windows PC: https://github.com/neuralartjourney/atelier
Follow the "Install" section of its README, step by step:
1. Check my PC first and tell me what you find: the Windows version, the graphics card and how much memory it
   has (Get-CimInstance Win32_VideoController), the RAM, and the free disk space.
2. Read the installer script, then run it in PowerShell as my normal user (never as administrator):
   irm https://raw.githubusercontent.com/neuralartjourney/atelier/main/installer.ps1 | iex
3. Atelier needs Strata (https://github.com/Niko1221/Strata), the engine that runs the model on the graphics card.
   If it is missing, the installer offers Strata's official installer: ask me before accepting.
4. If Strata has no model yet: run `strata launch` and help me choose a model that fits my graphics card's memory.
   Tell me its download size and ask me before downloading it. Then run the Atelier installer again.
5. Open Atelier from the Start menu and check that the model loads (the engine shows "ready", bottom left).
Rules: ask me before any installation, any download over 1 GB, and anything that needs administrator rights.
Do not change my security settings. If a step fails, show me the error and change something before trying again.
Explain what you do in simple words, in my language.
```

### What you need

- **Windows 10 or 11.**
- **A graphics card that Strata supports** (recent NVIDIA or AMD cards; see Strata's guide for the list and the
  memory each model needs).
- **A model.** Any model Strata can serve will do. The suggested one is **Swift Qwen4**, a variant of Qwen4-35B-A3B:
  [ukisai/Swift-Qwen4-35B-A3B-GSQ-RCO-GGUF](https://huggingface.co/ukisai/Swift-Qwen4-35B-A3B-GSQ-RCO-GGUF).
  It needs **Strata 0.2.31 or later**. There is also an uncensored version,
  [SC117/Swift-Qwen4-35B-A3B-abliterated-GSQ-RCO-GGUF](https://huggingface.co/SC117/Swift-Qwen4-35B-A3B-abliterated-GSQ-RCO-GGUF),
  tried here in size IQ3_S on a 24 GB card (about 39 GB to download, companion files included). Another uncensored
  model tried here, a larger one:
  [CreeJee/Concise-NemoChonk-Nano-95B-A7B-Derisked-Strata](https://huggingface.co/CreeJee/Concise-NemoChonk-Nano-95B-A7B-Derisked-Strata)
  in size Compact (about 41 GB to download with its companion files). It needs **Strata 0.2.36.1 or later** and only
  exists in the `.strata` format. On a 24 GB card with 64 GB of memory: loaded in about a minute, 65 to 75 tokens
  per second, tool calls and image reading. A third, lighter one:
  [Kujirachan/Muse-Glimmer-1.5-30B-CHiPS-Abliterated-GGUF](https://huggingface.co/Kujirachan/Muse-Glimmer-1.5-30B-CHiPS-Abliterated-GGUF)
  in size UD-IQ4_XS (about 18 GB to download with its companion files). It needs **Strata 0.2.40 or later**. On the
  same card: loaded in about 25 seconds, 60 to 80 tokens per second, tool calls and image reading (with Atelier 0.3.8
  or later). Models are not part of this
  repository: they belong to their authors and are downloaded from them, under their own licenses.

### By hand

Download `atelier.exe` from the [releases](https://github.com/neuralartjourney/atelier/releases/latest), or build
it (`cargo build --release`, with [Rust](https://rustup.rs)). Then tell Atelier where the engine's settings are,
in `%USERPROFILE%\.atelier\settings.json`:

```json
{
  "strata_config": "C:\\path\\to\\strata-my-model.json"
}
```

`strata models list --installed` shows the settings file of each installed model.

## Use

1. Open Atelier. There is no need to start the engine first.
2. Choose the folder to work on (the button on the right). It is remembered for next time.
3. Type your request at the bottom, then Enter. If the model is still loading, the request leaves as soon as it
   is ready (loading takes from a few dozen seconds to three minutes).

Shift+Enter starts a new line. Escape interrupts the work in progress, or answers "No" to an approval request. Typing `/` shows the commands;
`/aide` lists them all. `atelier --terminal` opens the same assistant as text in a terminal, and
`atelier -p "your request"` answers and exits, for scripts.

| Approval mode | What the assistant does without asking |
|---|---|
| approval asked | read and search |
| edits accepted | also edit the files of the working folder |
| plan (read only) | nothing but read: it proposes a plan |
| no questions | what was allowed in advance; the rest is refused without disturbing you |
| everything allowed | everything (`--dangerously-skip-permissions`, at your own risk) |

## LM Studio or Ollama instead of Strata (optional)

Atelier can also use a model running in LM Studio or Ollama. Open the program and load a model (in LM Studio:
"Developer" tab, then "Start server"). In Atelier, open the model menu (bottom right) and click
**Find LM Studio and Ollama models**, or type `/external`. Pick a model: the conversation continues with it, and the
choice is kept for the next time. Atelier then starts no engine of its own (the Strata engine it had started is
stopped, to free the graphics card). To go back to Strata, pick one of its models in the same menu.

In Ollama, set the context length to at least 32k in its settings, or it forgets the start of the conversation.

Atelier can also start another engine itself, without LM Studio being open: put one `.json` file per model in
`%USERPROFILE%\.atelier\modeles\`. The model then shows up in the model menu, and Atelier starts and stops its
engine like it does for Strata. Example with `llama-server` from llama.cpp:

```json
{
  "display_name": "My model",
  "model_name": "my-model",
  "port": 8181,
  "max_context": 65536,
  "engine_command": ["C:\\llama.cpp\\llama-server.exe", "--device", "Vulkan0", "--parallel", "1",
                     "-m", "C:\\models\\my-model.gguf",
                     "--host", "127.0.0.1", "--port", "8181", "--n-gpu-layers", "999",
                     "--ctx-size", "65536", "--jinja", "--reasoning-format", "deepseek"]
}
```

Use the same port as your Strata model (8181 by default): only one model runs at a time.

Which `llama-server`: take the build for your card from the
[llama.cpp releases](https://github.com/ggml-org/llama.cpp/releases): **CUDA** for NVIDIA, **Vulkan** (or HIP) for AMD.
Check `--device` with `llama-server --list-devices`: if the processor has its own graphics, the Vulkan build sees it
too and, without `--device`, spreads the model over both; the model then runs several times slower (measured here:
4.7 instead of the expected 30 tokens per second). With the CUDA build, write `CUDA0`, or leave `--device` out.
`--parallel 1` keeps the memory for one conversation instead of four.

## Dictation (optional)

Click the microphone next to "+" under the input box, or press F2, and speak: the text is written in the input box
while you talk, after what was already there. Click again (or F2) to finish; Esc cancels and leaves what you had
typed. Recognition runs on your computer, on the processor (the graphics card stays free for the model); nothing
is sent anywhere. Windows only for now.

It needs two files from whisper.cpp, which are not part of Atelier. Put them in `%USERPROFILE%\.atelier\voix\`:

- `parakeet-cli.exe` (with the DLLs next to it), from `whisper-bin-x64.zip` in the
  [whisper.cpp releases](https://github.com/ggml-org/whisper.cpp/releases) (release b5907 or later);
- the model `ggml-parakeet-tdt-0.6b-v3-q8_0.bin` (638 MB, MIT license) from
  [ggml-org/parakeet-GGUF](https://huggingface.co/ggml-org/parakeet-GGUF). It recognizes French, English and other
  European languages by itself.

`whisper-cli.exe` with a Whisper model also works, slower. The settings `voice_exe`, `voice_model` and
`voice_language` (Whisper only: `fr`, `en`… or `auto`) point elsewhere if you prefer.

## The built-in browser

The "🌐 Browser" button at the top of the window (or Ctrl+B) opens a web page next to the conversation. You browse in
it as usual, and the model can use the same page: open an address, read it, click, fill in a form, take a picture of
it. It is also handy to try a page the model has just written (`index.html` in your project).

- Reading a site asks for your approval once per site. Clicking and typing is a separate approval, always asked, even in
  "allow everything" mode. "Yes, and don't ask again" remembers that site for the session (`Browser(domain:example.com)`
  and `BrowserAct(domain:example.com)` in the `permissions` settings do it for good). Files of your working folder
  open without asking; a page the model opens cannot show files from outside it.
- The model never sees or fills in a password field: you type your passwords yourself. If you sign in to a site, the
  model can then read what that site shows you, once you have approved that site.
- The page runs in WebView2, the Edge engine that comes with Windows, with its own profile
  (`%USERPROFILE%\.atelier\navigateur`): the accounts opened in your usual browser are not there. Words typed in the
  address bar are searched on DuckDuckGo.
- It only works in the window (not with `--terminal` or `-p`). To remove it, put `"browser": false` in
  `settings.json`.

## Seeing and using the screen (optional, experimental)

Atelier can let the model look at your screen and use the mouse and keyboard, for tasks that have no command line:
it takes a screenshot, clicks at a point of the image, and types. This is off by default. To turn it on, start
Atelier with `--screen` or put `"screen_control": true` in the settings.

- Every gesture asks for your approval, even in "allow everything" mode, and the request says which window it
  targets. "Yes, and don't ask again" remembers one program for the session (`Screen(notepad.exe)` in the
  `permissions` settings does it for good). Keys that leave the program (Windows key, Alt+Tab) are always shown,
  and typing stops if another window comes to the front.
- The model can never click or type in Atelier's own window, so it cannot answer its own approval requests.
- It only works in the window (not with `--terminal` or `-p`), on the main screen.
- A screenshot shows the model everything that is on the screen, and the titles of the open windows. It stays on
  your computer as long as the model runs there; if you pointed `base_url` at another computer, it is sent there,
  like the rest of the conversation.
- How well this works depends on the model: it needs a model that reads images, and a local model may miss small
  targets. Photographing one window (`window`) gives it a sharper image than the whole screen.

## Creating images (optional)

Atelier can let the model create images: you write "make me an image of…", it writes the description, you give your
approval, and the image shows up in the conversation. It is saved as a PNG in the `images` folder of your project.
Everything happens on your computer.

Atelier does not draw by itself: it drives [ComfyUI](https://github.com/comfyanonymous/ComfyUI), which you install
yourself with at least one image model (AMD or NVIDIA card, depending on the ComfyUI build you pick). Then say in
`%USERPROFILE%\.atelier\settings.json` how to start it:

```json
{
  "image_engine_command": ["C:\\ComfyUI\\python_embeded\\python.exe", "-s", "ComfyUI\\main.py", "--disable-auto-launch"],
  "image_engine_cwd": "C:\\ComfyUI",
  "image_checkpoint": "flux1-schnell-fp8.safetensors",
  "image_steps": 4,
  "image_cfg": 1
}
```

- `image_engine_command` and `image_engine_cwd`: the command that starts ComfyUI, and its folder. Atelier starts it
  when an image is needed, then stops it. If you would rather start it yourself, only set
  `"image_engine_url": "http://127.0.0.1:8188"`.
- `image_checkpoint`: the model, as it is named in `models/checkpoints` (without this setting, the first one found).
  `image_steps` and `image_cfg` depend on the model: 4 and 1 for Flux schnell, 20 and 7 (the defaults) for SDXL.
- `image_workflow`: for a model that does not fit in a single file, give your own workflow, exported from ComfyUI in
  "API" format. Atelier puts the description, the size and the seed wherever you write `{{prompt}}`, `"{{width}}"`,
  `"{{height}}"` and `"{{seed}}"`. The workflow must end with a SaveImage node.

Good to know:

- The text model and the image model do not fit together on an ordinary graphics card. So Atelier stops the text
  engine it started, creates the image, then starts it again: allow one more minute per image. An engine you started
  yourself (Strata opened separately, LM Studio…) is not stopped.
- Every image asks for your approval; "Yes, and don't ask again" lasts for the session (`GenerateImage` in the
  `permissions` settings does it for good).
- If a program from the `busy_processes` list is open (a game), no image is created.
- Image model licenses vary: some forbid commercial use. Read the one that comes with yours.

## Creating videos from an image (optional)

The "Create a video" button, on the left, opens a separate page that needs no text model: choose an image, write what
should move (or nothing, for a gentle movement), click "Create the video". The film, an MP4 of 2 to 5 seconds with no
sound, shows up on the page and plays with one click in the browser panel. It is saved in your Videos folder, under
`Atelier`; the page lets you choose another one. Nothing leaves your computer.

You can also ask for it in a conversation: attach an image, say what should move, give your approval. The film then goes
to the `videos` folder of your project, and the page shows it with the others.

The first time, the page offers to install what is needed, in one click:
[ComfyUI](https://github.com/Comfy-Org/ComfyUI), the free software that makes the films (GPL-3 license), and a
[Wan 2.2](https://github.com/Wan-Video/Wan2.2) model (Apache 2.0 license). Everything comes from ComfyUI's official pages, on
GitHub and Hugging Face, and every file is checked. You choose the folder and the model:

| | Wan 2.2 14B, the best one | Wan 2.2 5B, smaller |
|---|---|---|
| To download, ComfyUI included | 37 GB | 18 GB |
| Free space to plan for | 47 GB | 28 GB |
| Graphics card | tested with 24 GB, and 64 GB of memory | 8 GB or more, according to ComfyUI |

- It takes Windows, and an NVIDIA card, a Radeon RX 7000 or newer, or an Intel Arc. The setup was tested with an AMD card;
  for NVIDIA and Intel, Atelier takes the official ComfyUI build made for them.
- You can stop, or close Atelier: the setup resumes where it was. The graphics card is tested before the model is
  downloaded.
- Already have ComfyUI? Click "I already have ComfyUI…" and show its folder. Atelier does not install a second one, and
  replaces none of your files: it adds what is missing to `models`.

To do everything yourself: set up ComfyUI as above, download the files from
[this repository](https://huggingface.co/Comfy-Org/Wan-2.2/tree/main/split_files), and put them in its `models` folder:

| Folder in `models` | Wan 2.2 14B (35 GB) | Wan 2.2 5B (17 GB) |
|---|---|---|
| `diffusion_models` | `wan2.2_i2v_high_noise_14B_fp8_scaled` and `wan2.2_i2v_low_noise_14B_fp8_scaled` | `wan2.2_ti2v_5B_fp16` |
| `loras` | `wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise` and `…_low_noise` (five times fewer steps) | |
| `vae` | `wan_2.1_vae` | `wan2.2_vae` |
| `text_encoders` | `umt5_xxl_fp8_e4m3fn_scaled` | `umt5_xxl_fp8_e4m3fn_scaled` |

Atelier finds the models that are there by itself and takes the 14B if it can. Nothing to set, unless you want to
change something:

- `video_quality`: the short side of the video, in pixels (480 by default, from 240 to 1080). 720 is sharper and much
  slower.
- `video_model`: `"5B"` or `"14B"`, to force one of the two.
- `video_workflow`: your own ComfyUI workflow in "API" format, for another model. It must contain `{{prompt}}` and
  `{{image}}`, and may contain `"{{width}}"`, `"{{height}}"`, `"{{frames}}"`, `"{{seconds}}"` and `"{{seed}}"`. It ends
  with a SaveVideo node.

Good to know: on an RX 7900 XTX, five seconds of film with the 14B took nine minutes, and two seconds with the 5B a little
under three. The card is fully busy meanwhile; if a text model was running, it is
stopped then started again, as for an image. An image without text or menus gives a much better film: letters melt as
soon as they move.

## Languages

The interface takes the language of Windows. To choose another one: `/langue en` in the app, `--lang en` on the
command line, or `"language": "en"` in the settings.

French is written in the code; every other language is a dictionary "French text → translation" in `langues/`.
To add or fix a language, copy `langues/gabarit.json` to `langues/xx.json` (or to
`%USERPROFILE%\.atelier\langues\xx.json`, which needs no rebuild), fill in the translations, and check your file
with `python outils/textes.py verifier`. A text without a translation falls back to English, then to French.

The translations were written with the help of an AI model and have not all been reviewed by native speakers:
corrections are welcome. The texts given to the model itself (its instructions, the descriptions of its tools) are
in French or in English. Right-to-left scripts (Arabic, Hebrew) are not supported by the window yet.

## State of the project

This is a young project, tried on one computer: Windows 11, an AMD graphics card, Strata 0.2.28 with a Qwen4 model,
and more briefly Strata 0.2.32 with Swift Qwen4, Strata 0.2.36.1 with NemoChonk Nano 95B, LM Studio and `llama-server`. Bug reports are welcome.

## Details

- The engine: if one is already running, Atelier connects to it, does not start a second one and does not stop it
  when closing. `/arreter` frees the graphics card without closing the app, `/demarrer` starts the engine again,
  `/etat` says where it stands. With `--no-engine`, Atelier only connects to a server that is already there
  (`atelier --no-engine --base-url http://127.0.0.1:8181`); the server must answer `/health` and
  `/v1/chat/completions` (or `/v1/models`, like LM Studio and Ollama). If a program listed in `busy_processes` is open (a game, for instance), the engine is not
  started. What the engine writes while starting is kept in `%USERPROFILE%\.atelier\moteur.log`.
- Strata installed by "Strata Terminal" works as is: Atelier uses its `python\python.exe`, and the `current` folder
  that follows its updates. The server Atelier starts itself listens only on this computer (`--host 127.0.0.1`).
- Access key: if the Strata server asks for one (it answers 401), Atelier sends it as `Authorization: Bearer`. It
  takes, in this order, the `api_key` setting of Atelier, the `STRATA_API_KEY` variable, then `api_key` (or the
  first of `api_keys`) in the Strata settings file. `"api_key": "none"` in Atelier's settings means no key.
- Uninterrupted work: the assistant completes the request without asking whether to continue. To make it stop and
  take stock every N steps with tools, set `"checkin_rounds": N` in `settings.json` (0, the default: never). You can also type while it works: your message is read between two steps, or at once with
  "⚡ Now" (Ctrl+Enter), which cuts the current thinking and resumes with your message, keeping the work done.
- Updating: the "Update" button, top left of the window, looks for the latest version published on GitHub; a second
  click downloads it, checks its SHA-256 checksum and replaces the program. The previous version stays next to it
  (`atelier.exe.ancien`). When it opens, Atelier looks once on GitHub for a newer version: the button then blinks;
  nothing is downloaded without your click. To stop it from looking on its own, put `"update_check": false` in
  `settings.json`.
- Pasting: Ctrl+V of a screenshot (or of files copied in Explorer) attaches it to the message, like dropping a file;
  pasted pictures are kept in `%USERPROFILE%\.atelier\collages\`.
- Limits: a command has 2 minutes by default and 10 at most; the model receives at most 30000 characters of a
  command's output (the rest is kept in a file); a file larger than 262144 bytes is read in pieces; the file list
  stops at 100 and the search at 250 results; the conversation is summarized automatically when it nears the
  model's memory: the latest exchanges and the current request stay unchanged.
- Reading outside the project: the assistant reads freely in the working folder. For a file elsewhere on the
  computer or on a network share, it asks for your approval (once per folder if you wish), unless you wrote that
  path yourself in your message. Changing `.git`, `.atelier`, `ATELIER.md` or `AGENTS.md` always asks.
- Safety copies: before replacing or changing a file, Atelier keeps a copy in `%USERPROFILE%\.atelier\copies\`
  for 30 days. `/annuler` (`/undo`) reverts the last change of the session.
- Background commands: the assistant can start a long command (a server, a build) without waiting for it, then read
  its output or stop it (`Background` tool). They stop when Atelier closes.
- In the window: Ctrl+F searches the conversation, the up arrow recalls your last messages, "copier" copies an
  answer or a code block, and the window size is remembered.
- With LM Studio or Ollama, Atelier reads the context size of the loaded model and whether it reads images. When
  that is not possible it assumes 32768 tokens; `external_max_context` and `external_vision` (true or false) in
  `settings.json` let you state them yourself.
- Settings, in `%USERPROFILE%\.atelier\settings.json` or `.atelier\settings.json` in a project: `strata_config`,
  `language`, `screen_control`, `base_url`, `model`, `effort`, `mode`, `max_tokens`, `permissions` (`allow` and `deny`, for example
  `"Shell(git status*)"`), `auto_engine`, `engine_command`, `engine_cwd`, `busy_processes`,
  `shell_default_timeout_ms`, `shell_max_timeout_ms`, `shell_output_max`, `autocompact_pct`.
- A project's own settings cannot grant it rights, since a downloaded folder could contain some. Those that start a
  program, change the server address, control the screen, allow actions (`allow`) or remove approval requests are
  ignored, and Atelier says so. For a folder you trust, add its path to `trusted_projects` in your own settings.
- A `deny` rule also applies to each command of a chain (`a; b`), and a path accepts a star: `"Read(*.env)"`,
  `"Read(C:\\secret\\*)"`. It is a safeguard, not an airtight wall.
- Data: conversations in `%USERPROFILE%\.atelier\sessions\`, full histories after a summary in `archives\`,
  long command outputs in `sorties\`. Instructions read at the start of every conversation:
  `%USERPROFILE%\.atelier\ATELIER.md`, then `ATELIER.md` and `AGENTS.md` of the project. Another assistant's files (`CLAUDE.md`) are never read.
- Tests: `cargo test`. They use a fake server and a fake engine; the real engine is never started.

## License

Atelier's code is under the MIT license (see `LICENSE`). Strata and the models have their own licenses, with
their authors.
