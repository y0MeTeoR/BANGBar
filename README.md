# Bar

Barre pour Windows 11, par **Bang Studio**.

Bar remplace la barre des tâches : îlots, pilule, réglages rapides, et les batteries des appareils à côté de l'horloge. Le logo est la marque BANG, en noir et blanc.

Contributeurs : y0MeTeoR, lishein, xoxxooo.

## Ce qu'il y a

- Îlots que l'on affiche, range et verrouille : horloge, applications, système, bureaux, fond d'écran, et le reste.
- Page **Icônes cachées** : les icônes de notification que Windows cache, chacune sur la barre, et un écrou qui ouvre les réglages.
- **Battery Hub** : les batteries Bluetooth que Windows connaît déjà, et quelques dongles que Bar lit lui-même. Les marques courtes restent près de l'horloge. Un îlot peut montrer chaque batterie avec son nom.
- Panneaux : accueil, réglages rapides, démarrage et recherche, notifications.
- **Recherche rapide** au milieu de l'écran avec Win+Espace, ou un autre raccourci : applications, fichiers, réglages, calculs et web, chacun au choix.
- Page **IA** : limites de Claude et de Codex, et îlot des agents d'OpenBot, avec leur conversation, leurs fils et la dictée.
- La barre se retire toute seule en plein écran et revient ensuite.
- Changement de fenêtre : grille, carrousel, spotlight, cartes, liste, bandeau.
- Curseur au choix, remis comme dans Windows quand Bar se ferme.
- Pont iPhone par Tailscale, avec un jeton dans l'en-tête `X-Bar-Token`. Rien n'est reçu tant que ce pont est éteint.
- Quarante langues.

## Compiler

Windows 11, Rust 1.90 ou plus récent, et les Build Tools MSVC.

Le profil du quotidien est `fast` :

```powershell
cargo build --profile fast -p bar-shell
```

Le programme est `target\fast\bar.exe`. Pour la version que l'on publie :

```powershell
cargo build --release -p bar-shell
```

Le programme est alors `target\release\bar.exe`. La publication le met en ligne sous le nom `Bar-Setup.exe` : un double-clic installe, au lieu de prendre la barre tout de suite.

## Lancer

```powershell
.\target\fast\bar.exe
```

Sans option, Bar prend la place de la barre des tâches Windows. Une deuxième fois, cela ouvre les réglages de la copie déjà lancée.

| Option | Effet |
| --- | --- |
| `--try` | À côté de la barre Windows : elle reste, et les raccourcis ne sont pas pris |
| `--quit` | Ferme la copie en cours |
| `--restore` | Fait revenir la barre des tâches Windows |
| `--version` | Affiche `Bar` et le numéro de version |

## Mises à jour

Bar demande à GitHub la dernière publication de [y0MeTeoR/BANGBar](https://github.com/y0MeTeoR/BANGBar). Rien ne s'installe seul : le réglage est dans **À propos**, et le remplacement attend un clic.

Une publication que Bar accepte :

- n'est ni un brouillon ni une préversion ;
- a une étiquette `vX.Y.Z`, le même numéro que `version` dans `Cargo.toml`, et une section de ce numéro dans `CHANGELOG.md` ;
- contient le fichier `Bar-Setup.exe`, le seul d'une publication.

Le fichier n'est pris que depuis `https://github.com/y0MeTeoR/BANGBar/releases/download/`. Bar compare la taille et l'empreinte SHA-256 que GitHub publie avec le fichier reçu. Le nouveau programme doit répondre `Bar X.Y.Z` à `--version` avant de prendre la place de l'ancien. L'ancien reste à côté (`bar.old.exe`) et revient si le nouveau ne démarre pas.

Pousser une étiquette `vX.Y.Z` lance ce contrôle et publie `Bar-Setup.exe`. Le dépôt doit être public : Bar interroge GitHub sans jeton, et un dépôt privé répond comme s'il n'y avait rien.

## Batteries

Les pilotes des appareils sans fil viennent de [BatteryHub](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) (GPL v3), dans `crates/batteries/native`. Ils tournent dans un processus à part.

## Licence

[GNU GPL v3.0](LICENSE), et seulement celle-là. Projet indépendant, sans lien avec Microsoft.
