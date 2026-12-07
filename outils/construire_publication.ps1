# Construit atelier.exe pour une publication : sans les chemins de l'ordinateur qui le construit.
#
#   powershell -ExecutionPolicy Bypass -File outils\construire_publication.ps1
#
# Le compilateur glisse dans le programme le chemin complet des fichiers source (pour ses messages d'erreur), donc
# le nom du compte Windows de la personne qui construit. Ce script les remplace par des noms neutres, construit en
# priorité basse, vérifie qu'aucun chemin du compte ne reste, et écrit l'empreinte SHA-256 à côté du programme :
#   publication\atelier.exe  et  publication\atelier.exe.sha256
$ErrorActionPreference = 'Stop'
$depot = Split-Path -Parent $PSScriptRoot
$profil = $env:USERPROFILE
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $profil '.cargo' }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $profil '.rustup' }
$env:RUSTFLAGS = "--remap-path-prefix=$cargo=cargo --remap-path-prefix=$rustup=rustup --remap-path-prefix=$depot=atelier --remap-path-prefix=$profil=profil"
Set-Location $depot
cmd /c "start /belownormal /wait /b cargo build --release --locked 2>&1" | Select-Object -Last 2
if ($LASTEXITCODE -ne 0) { throw "la construction a échoué" }
$exe = Join-Path $depot 'target\release\atelier.exe'
# Le nom du compte ne doit plus apparaître, ni en texte simple ni en texte large (deux octets par lettre).
$nom = Split-Path -Leaf $profil
$octets = [IO.File]::ReadAllBytes($exe)
$restes = 0
foreach ($codage in @([Text.Encoding]::ASCII, [Text.Encoding]::Unicode)) {
    $texte = $codage.GetString($octets)
    $restes += ([regex]::Matches($texte, [regex]::Escape("Users\$nom"), 'IgnoreCase')).Count
    $restes += ([regex]::Matches($texte, [regex]::Escape("Users/$nom"), 'IgnoreCase')).Count
}
if ($restes -gt 0) { throw "le programme contient encore $restes chemin(s) du compte : rien n'est publié" }
$sortie = Join-Path $depot 'publication'
New-Item -ItemType Directory -Force -Path $sortie | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $sortie 'atelier.exe') -Force
$empreinte = (Get-FileHash -LiteralPath (Join-Path $sortie 'atelier.exe') -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText((Join-Path $sortie 'atelier.exe.sha256'), "$empreinte  atelier.exe`n", (New-Object Text.UTF8Encoding($false)))
"programme : $(Join-Path $sortie 'atelier.exe') ($((Get-Item (Join-Path $sortie 'atelier.exe')).Length) octets)"
"empreinte : $empreinte"
"chemins du compte dans le programme : 0"
