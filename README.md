# Tchiniss Companion

Une application de bureau simple pour discuter sur un réseau [MeshCore](https://github.com/meshcore-dev/MeshCore) avec un module « Companion » relié en Bluetooth.

*A clean desktop companion for MeshCore radios over Bluetooth LE, written in Rust. The interface is in French.*

![Carte des relais captés en direct autour de Liège](docs/carte.png)

*Toutes les images montrent le mode démo : les personnes, les relais et les messages sont inventés, et placés autour de Liège.*

## Ce qu'elle fait

- Trouve le module, demande son code PIN, puis se reconnecte seule.
- Envoie et reçoit des messages privés et des messages de canal, avec leur état : en attente, passé, sans confirmation ou non envoyé.
- Montre par quels relais un message est passé.
- Affiche les relais captés en direct, sur une carte, et teste chaque liaison en **réception (RX)** et en **émission (TX)**.
- Règle le nom, le code PIN et la position du module.
- Propose un mode démo, « Essayer sans module », qui ne demande aucun matériel.

## En images

| Conversation | Parcours d'un message |
| --- | --- |
| ![Conversation avec l'état de chaque message](docs/messages.png) | ![Relais traversés par un message](docs/parcours.png) |

| Fiche d'un relais | Réglages du module |
| --- | --- |
| ![Fiche d'un relais avec sa position et son signal](docs/relais.png) | ![Nom et position du module](docs/module.png) |

L'application suit le thème clair ou sombre de l'ordinateur.

![Carte en thème sombre](docs/carte-sombre.png)

## Installation

Téléchargez le fichier de votre système dans la page « Releases » du projet.

- **macOS** (Apple et Intel) : ouvrez le zip, puis glissez « Tchiniss Companion » dans Applications. L'application n'est pas signée par un compte développeur Apple. À la première ouverture, macOS la bloque : allez dans Réglages Système, Confidentialité et sécurité, puis cliquez sur « Ouvrir quand même ».
- **Windows** : ouvrez le zip et lancez « Tchiniss Companion ». Si Windows affiche un avertissement, choisissez « Informations complémentaires », puis « Exécuter quand même ».
- **Linux** : décompressez l'archive et lancez « Tchiniss Companion ». Elle est construite sous Ubuntu 24.04, et un système plus ancien peut la refuser.

### Depuis le code

Il faut [Rust](https://rustup.rs) 1.96 ou plus récent.

```sh
cargo run --release
```

Le programme obtenu se trouve dans `target/release`. Sur macOS, il prépare à côté de lui « Tchiniss Companion.app » au premier lancement.

| Système | État |
| --- | --- |
| macOS | Utilisé et testé |
| Linux, Windows | Construit automatiquement, mais jamais essayé avec un vrai module |

Sous Linux, le Bluetooth demande les fichiers de développement de D-Bus, par exemple `libdbus-1-dev` et `pkg-config` sous Debian.

Au premier lancement, macOS demande l'accès au Bluetooth. Un module ne parle qu'à un appareil à la fois : déconnectez d'abord votre téléphone.

## Vie privée

- Les conversations restent sur l'ordinateur. Elles y sont enregistrées **en clair**, dans un dossier réservé à votre compte :
  - macOS : `~/Library/Application Support/Tchiniss Companion`
  - Linux : `~/.local/share/Tchiniss Companion`
  - Windows : `%APPDATA%\Tchiniss Companion`
- La seule connexion à internet sert à charger le fond de carte auprès d'OpenStreetMap, qui voit donc la zone affichée. Les images sont gardées 30 jours.
- La position de l'ordinateur n'est demandée que si vous cliquez sur le bouton prévu. Elle n'est envoyée au module que si vous l'enregistrez.
- Le module ne joint sa position à ses annonces que si vous activez ce partage.

## Développement

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

### Publier une version

Sur GitHub, créez une release dont le nom d'étiquette ressemble à `v1.0.0`, puis publiez-la. Pour un essai, utilisez `v1.0.0-test` et cochez « Set as a pre-release ». Les fichiers macOS, Windows et Linux sont construits et ajoutés tout seuls, avec ce numéro de version. Pour construire sans rien publier : onglet Actions, « Version à télécharger », « Run workflow ».

### Organisation du code

| Fichier | Rôle |
| --- | --- |
| `src/protocol.rs` | Trames du protocole Companion |
| `src/session.rs` | Dialogue avec le module, une commande à la fois |
| `src/ble.rs` | Recherche, connexion et reconnexion Bluetooth |
| `src/trace.rs` | Parcours des messages |
| `src/sim.rs` | Module simulé, pour la démo et les tests |
| `src/map.rs` | Fond de carte |
| `src/store.rs` | Enregistrement des conversations |
| `src/ui.rs`, `src/ui/` | Écrans |

Options utiles : `--demo` ouvre le module simulé, et `--demo --view map --screenshot image.png` enregistre un écran puis quitte. `TCHINISS_DATA` change le dossier des données.

## À venir

Les prochaines améliorations sont dans [TODO.md](TODO.md).

## Crédits

Crafted with ❤️ in 🇧🇪 by [iooner](https://iooner.io) @ [Liège Hackerspace](https://lghs.be)

- Protocole : [MeshCore](https://github.com/meshcore-dev/MeshCore). Cette application est indépendante et n'est pas un produit officiel du projet.
- Carte : © les contributeurs d'[OpenStreetMap](https://www.openstreetmap.org/copyright).
- Police : [Inter](https://github.com/rsms/inter), sous licence SIL Open Font License 1.1, dont le texte est dans `assets/Inter-OFL.txt`.
