# Tchiniss Companion

Une application de bureau simple pour discuter sur un réseau [MeshCore](https://github.com/meshcore-dev/MeshCore) avec un module « Companion » relié en Bluetooth.

*A clean desktop companion for MeshCore radios over Bluetooth LE, written in Rust. The interface is in English, French and Dutch, and you can switch at any time.*

*Een eenvoudige desktop-app voor MeshCore-modules via bluetooth. De app is beschikbaar in het Nederlands, Frans en Engels.*

![Carte des relais captés en direct autour de Liège](docs/carte.png)

*Toutes les images montrent le mode démo : les personnes, les relais et les messages sont inventés, et placés autour de Liège.*

## Ce qu'elle fait

- Trouve le module, demande son code PIN, puis se reconnecte seule.
- Envoie et reçoit des messages privés et des messages de canal, avec leur état : en attente, passé, sans confirmation ou non envoyé.
- Renvoie un message privé resté sans confirmation en cherchant un nouveau chemin : d'elle-même après 15 secondes, 1 minute puis 3 minutes, ou quand vous cliquez sur « Renvoyer ». Un clic sur « Annuler » arrête les essais automatiques.
- Signale un message privé par une notification du système, avec un son, sauf pour une conversation en sourdine ou pour celle que vous avez sous les yeux. Les réglages permettent de couper le son ou les notifications.
- Propose « Traduire » sous un message écrit dans une autre langue que celle de l'application. La langue est reconnue sur l'ordinateur, et rien n'est traduit sans votre clic. Avant la première traduction, l'application dit où part le texte et demande votre accord.
- Retrouve un message en tapant quelques mots au-dessus des conversations, sans tenir compte des majuscules ni des accents, et l'enregistre au besoin dans un fichier texte, avec la date, l'heure et l'auteur de chaque message.
- Montre par quels relais un message est passé.
- Ouvre la fiche d'une personne en cliquant sur son nom, et celle d'un relais en cliquant sur une étape du parcours. Si son annonce a été entendue, la personne peut être ajoutée aux contacts d'ici.
- Affiche les relais captés en direct, sur une carte, et teste chaque liaison en **réception (RX)** et en **émission (TX)**.
- Montre, sur la fiche complète d'un contact, les derniers relais par lesquels il est passé.
- Ajoute un contact à partir de son lien `meshcore://`, d'un morceau de ce lien ou de sa clé publique, après confirmation. Une liste de liens collée d'un coup ajoute plusieurs canaux et contacts ensemble, en montrant d'abord ceux qui sont déjà là.
- Montre le QR code de votre module, pour qu'on vous ajoute depuis un téléphone, et celui de chaque contact.
- Ajoute un canal avec son lien, sa clé ou l'image de son QR code, en crée un privé ou public par son nom, et le partage par QR code ou en copiant son lien.
- Supprime un canal ou un contact du module, après confirmation. « Sélectionner », en haut des listes, en supprime plusieurs après une seule confirmation. Un clic droit sur une conversation la met en favori, en tête de liste, ou en sourdine, sans compteur ni pastille.
- Demande confirmation avant de quitter, sauf si vous l'avez désactivé. La colonne des conversations s'élargit en tirant sur son bord.
- Règle le nom, le code PIN et la position du module. Sur macOS, propose au lancement de mettre cette position à jour.
- Sauvegarde les conversations, les contacts, les canaux et les réglages dans un fichier, et les restaure sans rien effacer, y compris sur un autre ordinateur. Les contacts et les canaux peuvent aussi être remis dans un module remplacé ou réinitialisé.
- Se met à jour seule : une nouvelle version se télécharge en arrière-plan, s'installe quand vous quittez l'application, puis montre ce qui a changé.
- Affiche le nombre de messages non lus dans le titre de la fenêtre et, sur macOS, sur l'icône du Dock.
- Place son icône près de l'horloge, sur macOS et Windows : elle montre les messages non lus et rouvre la fenêtre. Sous Windows et Linux, un point rouge apparaît sur l'icône de la barre des tâches quand un message arrive pendant que la fenêtre est réduite ou derrière une autre.
- Met l'horloge du module à l'heure, à chaque connexion ou sur demande.
- Parle français, néerlandais et anglais.
- Propose un mode démo, « Essayer sans module », qui ne demande aucun matériel.

## En images

| Conversation | Parcours d'un message |
| --- | --- |
| ![Conversation avec l'état de chaque message](docs/messages.png) | ![Relais traversés par un message](docs/parcours.png) |

| Fiche d'un relais | Réglages du module |
| --- | --- |
| ![Fiche d'un relais avec sa position et son signal](docs/relais.png) | ![Nom et position du module](docs/module.png) |

Une petite barre, en bas de la fenêtre, permet de choisir la langue et l'apparence : jour, nuit ou comme l'ordinateur. La roue dentée, au centre, ouvre la sauvegarde, la recherche de mises à jour et les nouveautés.

![Carte en thème sombre](docs/carte-sombre.png)

## Installation

Téléchargez le fichier de votre système dans la page « Releases » du projet.

- **macOS** (Apple et Intel) : ouvrez le zip, puis glissez « Tchiniss Companion » dans Applications. Les mises à jour automatiques ne fonctionnent pas tant qu'elle reste dans Téléchargements. L'application n'est pas signée par un compte développeur Apple. À la première ouverture, macOS la bloque : allez dans Réglages Système, Confidentialité et sécurité, puis cliquez sur « Ouvrir quand même ».
- **Windows** : ouvrez le zip et lancez « Tchiniss Companion ». Si Windows affiche un avertissement, choisissez « Informations complémentaires », puis « Exécuter quand même ».
- **Linux** : décompressez `tchiniss-companion-linux-x86_64.tar.gz` et lancez le programme `tchiniss-companion` qui s'y trouve, par exemple avec `./tchiniss-companion/tchiniss-companion`. Elle est construite sous Ubuntu 24.04, et un système plus ancien peut la refuser. Jusqu'à la 1.1.5, le dossier et le programme s'appelaient « Tchiniss Companion », avec un espace. Au premier lancement de la 1.1.6, ils prennent le nom `tchiniss-companion`, et un lien reste à chaque ancienne place pour que vos raccourcis marchent encore. Ce que vous aviez déjà renommé à la main est laissé tel quel.

Les versions suivantes s'installent seules, à partir de la 1.1.3. Si l'application se trouve dans un dossier protégé, comme `/opt` ou `Program Files`, elle vous propose de les télécharger.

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

- Les conversations, une copie des contacts et des canaux du module, les signaux relevés et vos réglages restent sur l'ordinateur. Ils y sont enregistrés **en clair**, dans un dossier réservé à votre compte :
  - macOS : `~/Library/Application Support/Tchiniss Companion`
  - Linux : `~/.local/share/tchiniss-companion`. Jusqu'à la 1.1.5, c'était `~/.local/share/Tchiniss Companion` : l'application le renomme d'elle-même. Si les deux existent, par exemple après un renommage à la main, leurs conversations sont réunies et l'ancien dossier est gardé de côté sous le nom `tchiniss-companion.ancien-1`.
  - Windows : `%APPDATA%\Tchiniss Companion`
- Une sauvegarde est un fichier **en clair** lui aussi : qui l'ouvre peut lire vos messages. Elle contient aussi le nom, la clé publique et la position connue de vos contacts, ainsi que le nom et la clé de vos canaux : qui la possède peut lire ces canaux. La clé privée du module n'y est pas.
- Les annonces entendues (nom, clé publique, position que chacun diffuse et relais traversés) sont gardées 30 jours sur l'ordinateur.
- L'application ne se connecte à internet que pour deux choses, plus la traduction si vous la demandez. Elle charge le fond de carte auprès d'OpenStreetMap, qui voit donc la zone affichée, et garde ces images 30 jours. Au lancement, puis toutes les 12 heures et quand vous le demandez, elle interroge aussi GitHub pour connaître le numéro de la dernière version, et télécharge celle-ci si elle est plus récente. Aucun message, contact ni position du module n'est envoyé.
- Quand vous cliquez sur « Traduire », le texte de ce message est envoyé sur internet au service [MyMemory](https://mymemory.translated.net), avec l'adresse IP de votre ordinateur. Ni l'auteur, ni vos contacts, ni votre position ne sont envoyés. Sans adresse e-mail, le service traduit environ 5 000 caractères par jour. Avec une adresse indiquée dans les réglages, la limite passe à 50 000, et cette adresse est envoyée avec chaque traduction. L'accord se demande une fois par ordinateur, et ne vient jamais d'une sauvegarde. Les réglages permettent de ne plus proposer la traduction.
- Une notification montre le nom de l'expéditeur et le début du message. Selon les réglages du système, elle peut rester visible sur l'écran verrouillé ou dans le centre de notifications. Elle se coupe dans les réglages de l'application, ou dans ceux du système.
- La position de l'ordinateur n'est lue que si vous cliquez sur le bouton prévu, y compris quand l'application le propose au lancement. Elle n'est envoyée au module que si vous l'enregistrez.
- Le module ne joint sa position à ses annonces que si vous activez ce partage.

## Développement

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

### Publier une version

Sur GitHub, créez une release dont le nom d'étiquette ressemble à `v1.0.0`, puis publiez-la. Pour un essai, utilisez `v1.0.0-test` et cochez « Set as a pre-release ». Les fichiers macOS, Windows et Linux sont construits et ajoutés tout seuls, avec ce numéro de version. Pour Linux, c'est `tchiniss-companion-linux-…`. Une version Linux jusqu'à la 1.1.5 ne trouve plus de quoi se mettre à jour seule : il faut télécharger la nouvelle une fois à la main. Si un système échoue, par exemple faute de machine macOS libre chez GitHub, les autres fichiers sont joints quand même : relancez alors le travail en échec avec « Re-run failed jobs ». Pour construire sans rien publier : onglet Actions, « Version à télécharger », « Run workflow ».

L'application signale une release à ceux qui ont un numéro **plus petit** : pour chaque nouvelle version, augmentez-le, par exemple `v1.1.9` après `v1.1.8`. Inscrivez-le aussi dans le code avant le commit, avec `bash packaging/version.sh v1.1.9`, et décrivez ce qui change dans `src/ui/whatsnew.rs` : la fenêtre « Quoi de neuf » s'ouvre une fois après la mise à jour. La mise à jour part une fois les fichiers joints. Les « pre-release » ne sont jamais proposées.

Attention : une release publiée s'installe **sans rien demander** chez toutes les personnes qui ont l'application. Avant de remplacer l'ancienne version, l'application contrôle l'empreinte du fichier annoncée par GitHub et vérifie que la nouvelle démarre. Les fichiers ne portent pas de signature : la sécurité repose donc sur l'accès au compte GitHub. Pour retirer une version, supprimez sa release. Ceux qui l'ont déjà installée la gardent jusqu'à la suivante.

### Organisation du code

| Fichier | Rôle |
| --- | --- |
| `src/protocol.rs` | Trames du protocole Companion |
| `src/session.rs` | Dialogue avec le module, une commande à la fois |
| `src/ble.rs` | Recherche, connexion et reconnexion Bluetooth |
| `src/trace.rs` | Parcours des messages |
| `src/card.rs` | Lecture des liens de contact et de canal |
| `src/lang.rs` | Français, anglais et néerlandais : `t!("Bonjour", "Hello", "Hallo")` |
| `src/sim.rs` | Module simulé, pour la démo et les tests |
| `src/map.rs` | Fond de carte |
| `src/store.rs` | Enregistrement des conversations |
| `src/backup.rs` | Fichier de sauvegarde |
| `src/logo.rs` | Logo de l'application, avec ou sans point rouge |
| `src/notify.rs` | Notifications du système |
| `src/tray.rs` | Icône près de l'horloge, sur macOS et Windows |
| `src/translate.rs` | Langue d'un message et traduction par MyMemory |
| `src/update.rs` | Recherche d'une nouvelle version sur GitHub |
| `src/install.rs` | Téléchargement, contrôle et mise en place d'une nouvelle version |
| `src/ui.rs`, `src/ui/` | Écrans |

Options utiles : `--demo` ouvre le module simulé, et `--demo --view map --screenshot image.png` enregistre un écran puis quitte. `--lang fr`, `--lang en` ou `--lang nl` impose la langue. `TCHINISS_DATA` change le dossier des données.

## À venir

Les prochaines améliorations sont dans [TODO.md](TODO.md).

## Crédits

Crafted with ❤️ in 🇧🇪 by [iooner](https://iooner.io) @ [Liège Hackerspace](https://lghs.be)

- Licence : [MIT](LICENSE).
- Protocole : [MeshCore](https://github.com/meshcore-dev/MeshCore). Cette application est indépendante et n'est pas un produit officiel du projet.
- Carte : © les contributeurs d'[OpenStreetMap](https://www.openstreetmap.org/copyright).
- Police : [Inter](https://github.com/rsms/inter), sous licence SIL Open Font License 1.1, dont le texte est dans `assets/Inter-OFL.txt`.
