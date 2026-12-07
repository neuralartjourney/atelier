"""Assemble installer.ps1 à partir de son gabarit et de ses textes.

    python outils/assembler_installeur.py

Les textes (outils/installer.textes.json, lisibles, avec leurs accents) sont insérés dans le gabarit
(outils/installer.gabarit.ps1) sous forme échappée, pour que installer.ps1 reste en ASCII pur : il se lit alors de la
même façon depuis un fichier et par « irm | iex », dans Windows PowerShell 5.1 comme dans PowerShell 7.
"""

import json
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent


def main() -> int:
    gabarit = (RACINE / "outils" / "installer.gabarit.ps1").read_text(encoding="utf-8")
    textes = json.loads((RACINE / "outils" / "installer.textes.json").read_text(encoding="utf-8"))
    reference = set(textes["fr"])
    for langue, table in textes.items():
        manquants = sorted(reference - set(table))
        en_trop = sorted(set(table) - reference)
        if manquants or en_trop:
            print(f"{langue} : manquants {manquants}, en trop {en_trop}")
            return 1
    bloc = json.dumps(textes, ensure_ascii=True, indent=1, sort_keys=True)
    if "'@" in bloc:
        print("un texte contient '@ au début d'une ligne : impossible dans un bloc PowerShell")
        return 1
    sortie = gabarit.replace("@@TEXTES@@", bloc)
    try:
        sortie.encode("ascii")
    except UnicodeEncodeError as erreur:
        print(f"le gabarit doit rester en ASCII pur : {erreur}")
        return 1
    (RACINE / "installer.ps1").write_text(sortie, encoding="ascii", newline="\n")
    print(f"installer.ps1 écrit ({len(textes)} langues, {len(reference)} textes par langue)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
