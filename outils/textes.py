"""Les textes à traduire : les retrouver dans le code et vérifier les dictionnaires.

    python outils/textes.py gabarit            écrit langues/gabarit.json (tous les textes, traduction vide)
    python outils/textes.py verifier           dit, pour chaque langue, ce qui manque, ce qui est en trop,
                                               et les traductions qui ont perdu un « {nom} »
    python outils/textes.py manquants en       écrit sur la sortie les textes sans traduction en anglais

Un texte à traduire est un littéral passé à t!(…), tn!(…) ou tm!(…) dans src/ (tm! : texte destiné au modèle). La clé d'un dictionnaire est ce texte
français, exactement.
"""

import json
import re
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
MARQUE = re.compile(r"\bt([nm]?)!\(\s*\"")
TROU = re.compile(r"\{([A-Za-z_][A-Za-z0-9_]*)\}")
ECHAPPEMENTS = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}


def lire_litteral(source: str, debut: int) -> str:
    """Lit un littéral de chaîne Rust à partir du caractère qui suit le guillemet ouvrant."""
    morceaux = []
    i = debut
    while source[i] != '"':
        c = source[i]
        if c != "\\":
            morceaux.append(c)
            i += 1
            continue
        suivant = source[i + 1]
        if suivant == "\n" or (suivant == "\r" and source[i + 2] == "\n"):
            # Une barre oblique en fin de ligne : la suite de la chaîne reprend après les blancs de la ligne suivante.
            i += 2
            while source[i] in " \t\r\n":
                i += 1
        elif suivant == "u":
            fin = source.index("}", i)
            morceaux.append(chr(int(source[i + 3:fin], 16)))
            i = fin + 1
        elif suivant == "x":
            morceaux.append(chr(int(source[i + 2:i + 4], 16)))
            i += 4
        else:
            morceaux.append(ECHAPPEMENTS[suivant])
            i += 2
    return "".join(morceaux)


def textes_du_code(pour_le_modele: bool | None = None) -> list[str]:
    """Les textes à traduire. pour_le_modele : None pour tous, True pour ceux marqués tm! seulement (destinés au
    modèle), False pour ceux que la personne voit (un texte marqué des deux façons compte comme vu)."""
    vus: dict[str, bool] = {}
    for fichier in sorted((RACINE / "src").glob("*.rs")):
        source = fichier.read_text(encoding="utf-8")
        for marque in MARQUE.finditer(source):
            texte = lire_litteral(source, marque.end())
            vus[texte] = vus.get(texte, True) and marque.group(1) == "m"
    return [t for t, modele in vus.items() if pour_le_modele is None or modele == pour_le_modele]


def dictionnaires() -> dict[str, dict[str, str]]:
    trouves = {}
    for fichier in sorted((RACINE / "langues").glob("*.json")):
        if fichier.stem != "gabarit":
            trouves[fichier.stem] = json.loads(fichier.read_text(encoding="utf-8-sig"))
    return trouves


def main() -> int:
    commande = sys.argv[1] if len(sys.argv) > 1 else "verifier"
    textes = textes_du_code()
    if commande == "gabarit":
        sortie = RACINE / "langues" / "gabarit.json"
        sortie.write_text(json.dumps({t: "" for t in textes}, ensure_ascii=False, indent=1) + "\n", encoding="utf-8", newline="\n")
        print(f"{len(textes)} textes dans {sortie.relative_to(RACINE)}")
        return 0
    if commande == "manquants":
        # L'anglais traduit tout ; les autres langues peuvent laisser à l'anglais les textes destinés au modèle.
        if sys.argv[2] != "en" and "--tout" not in sys.argv:
            textes = textes_du_code(pour_le_modele=False)
        dico = dictionnaires().get(sys.argv[2], {})
        sys.stdout.reconfigure(encoding="utf-8")
        print(json.dumps({t: "" for t in textes if not dico.get(t)}, ensure_ascii=False, indent=1))
        return 0
    faute = False
    connus = set(textes)
    for langue, dico in dictionnaires().items():
        manquants = [t for t in textes if not dico.get(t)]
        en_trop = [t for t in dico if t not in connus]
        troues = [t for t, v in dico.items() if v and set(TROU.findall(t)) - set(TROU.findall(v))]
        vus = textes_du_code(pour_le_modele=False)
        vus_manquants = [t for t in vus if not dico.get(t)]
        print(f"{langue} : interface {len(vus) - len(vus_manquants)} sur {len(vus)}, tout {len(textes) - len(manquants)} sur {len(textes)}, {len(en_trop)} en trop, {len(troues)} avec un trou perdu")
        for t in troues:
            print(f"   trou perdu : {t[:90]!r}")
        faute = faute or bool(troues)
    return 1 if faute else 0


if __name__ == "__main__":
    sys.exit(main())
