# BANGBar

Shell / barre flottante Windows 11 native en Rust — légère, personnalisable et pensée pour un usage quotidien sans lourdeur.

## Fonctionnalités principales

- **Barre épurée & îlot Système unifié** : regroupe **CPU + Mémoire + Disques** (et GPU en option) dans un seul îlot compact et un panneau détaillé unique.
- **Page dédiée « Nouveautés »** tout en haut des Paramètres : toutes les options avancées et le préréglage *Barre épurée* en 1 clic au même endroit.
- **Menu Paramètres persistant** : reste ouvert pendant que tu testes Alt+Tab ou la barre à côté, et ne se ferme que quand tu cliques pour le fermer.
- **Alt+Tab avancé (6 styles)** : `Grille`, `Carrousel`, `Spotlight` (liste + grand aperçu HD), `Cartes`, `Liste`, `Bandeau`, filtres par écran / bureau virtuel, regroupement par app, ouverture immédiate.
- **Curseurs personnalisés** : styles intégrés (`Minimaliste`, `Verre`, `macOS`, `Point`) ou fichier `.cur` / `.ani`, avec restauration automatique du curseur Windows à la fermeture ou en cas de crash.
- **Réponse rapide aux notifications** : réponse inline directe depuis le panneau Notifications pour les apps compatibles (WhatsApp Desktop, etc.).
- **Pont iPhone via Tailscale (sans Wi-Fi ni KDE Connect)** : serveur HTTP local sécurisé par jeton (`X-Smooth-Token`) pour recevoir notifications (`POST /notify`), presse-papiers (`POST /clipboard`) et fichiers (`POST /file`) depuis Raccourcis iOS en 4G/5G.
- **Productivité intégrée** : Notes rapides, Calculatrice avec historique dans le panneau Accueil, et ancrage rapide de fenêtres (gauche / droite / agrandir / centrer) au clic droit.

## Téléchargement

Télécharge directement la dernière version compilée (`BANGBar.exe`) dans l'onglet **Releases** de ce dépôt.

## Compilation locale (Windows 11 / Rust + MSVC)

```powershell
.\build.ps1 -Profile release
```

## Licence

Distribué sous licence **GNU GPL v3.0** ([LICENSE](LICENSE)), basé sur le projet open-source Smooth.
