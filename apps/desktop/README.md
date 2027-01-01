# Mayoli sur ordinateur

Cette mini-app joue au quiz [Les bébés animaux](../../modules/bebes-animaux/README.md) sans robot. Elle sert aussi à régler un robot Mayoli. Elle utilise le même cœur Rust et le même fichier signé que le [robot K151](../k151/README.md).

## Jouer

- **Commencer ou reprendre** : clic, toucher ou Entrée sur le personnage.
- **Faire une pause** : dire « attends » à Mayoli.
- **Arrêter** : bouton « Arrêter » ou Échap, à tout moment, même sans hôte.
- **Repères** : un micro barré (micro coupé), un visage souriant (Mayoli écoute), un visage avec deux barres (en pause, Mayoli écoute). Ils sont fixes et se distinguent sans lire et sans couleur.

Le micro s’ouvre seulement après l’affichage du repère d’écoute. Masquer ou réduire la fenêtre, verrouiller l’écran ou mettre l’ordinateur en veille coupe le micro et efface l’échange. Au retour, un geste est nécessaire. Fermer la fenêtre efface la partie.

## Compiler et lancer

Il faut Rust 1.99 ou plus récent. Sous Linux, installez aussi `libasound2-dev`, `pkg-config` et `curl`.

```sh
cargo run -p mayoli-desktop
```

Cette commande ouvre l’interface sans moteur vocal. Pour jouer hors ligne avec l’hôte intégré, préparez les [outils natifs](../../crates/host/README.md#desktop-engines-and-tests), puis compilez les deux moteurs à côté de l’app.

```sh
cargo build --release -p mayoli-host -p mayoli-desktop --features mayoli-desktop/native --bins
target/release/mayoli
```

L’app range les modèles, les jeux, la liste de rappels et le dernier état du robot dans son dossier.

| Système | Dossier (`models` et `games`) |
| --- | --- |
| macOS | `~/Library/Application Support/Mayoli` |
| Windows | `%USERPROFILE%\AppData\Local\Mayoli` |
| Linux | `~/.local/share/mayoli` |

Pour essayer l’app sans toucher au trousseau, lancez-la avec `RUNE_CREDENTIALS=memory`. Les jeux restent dans leur dossier habituel.

Pour distribuer l’app, placez `mayoli-whisper` et `mayoli-luth` à côté de `mayoli`. Une app macOS doit déclarer `NSMicrophoneUsageDescription`, par exemple avec l’option `--mic` de `rune bundle`. Joignez les licences des polices, [Fredoka](assets/fonts/Fredoka-OFL.txt) et [Nunito](assets/fonts/Nunito-OFL.txt).

## Réglages de l’adulte

Le système demande d’abord l’identité de l’adulte : Touch ID ou mot de passe sous macOS, Windows Hello ou mot de passe sous Windows, polkit sous Linux. Sous Linux, installez une fois la règle fournie.

```sh
sudo install -Dm644 apps/desktop/linux/ch.creolabs.mayoli.policy /usr/share/polkit-1/actions/ch.creolabs.mayoli.policy
```

Les réglages restent dans le trousseau du système. Ils se ferment quand la fenêtre disparaît. Si Mayoli ne peut pas les lire, il joue avec cet ordinateur et affiche un avertissement.

Le système redemande l’identité de l’adulte avant chaque changement d’accès, d’hôte, de trajet ou de jeu installé. Tout se fait aussi au clavier avec Tab, Entrée et Échap. Les textes suivent la taille choisie dans le système.

### Préparer la voix et l’IA

L’onglet « Voix et IA » affiche les trois modèles et leur taille, environ 1,8 Go au total. Téléchargez-les une fois ou importez un dossier qui les contient déjà. L’app vérifie chaque fichier avant de l’utiliser. Un téléchargement interrompu reprend là où il s’est arrêté. Si un modèle est abîmé, l’app l’efface et propose de le télécharger à nouveau.

Ensuite, il suffit d’ouvrir Mayoli. « Tester » envoie une phrase d’essai à l’hôte choisi, micro coupé, avec la voix et l’IA chargées ensemble. Si la mémoire manque, l’app le dit et garde tous les autres réglages disponibles.

### Associer un robot

1. Faites le geste d’association sur le robot. Il affiche un code à six chiffres, valable deux minutes.
2. La première fois, connectez cet ordinateur au Wi-Fi temporaire du robot avec le mot de passe affiché.
3. Dans l’onglet « Robot », copiez le code et choisissez « Associer ».
4. Indiquez le Wi-Fi de la maison, puis reconnectez cet ordinateur à ce Wi-Fi. L’app retrouve le robot à sa nouvelle adresse.

Pour ajouter un appareil, refaites le geste. Sur le nouvel appareil, copiez le code et l’adresse du robot. Un appareil déjà autorisé doit accepter la demande. Le robot garde quatre appareils au maximum. Si le robot change d’adresse et ne répond plus, saisissez la nouvelle et choisissez « Utiliser cette adresse ».

L’onglet sépare les appareils autorisés, l’hôte actif, les trajets de la voix et l’écoute réelle. « Micro autorisé » indique un droit. « Mayoli écoute » indique que le micro est ouvert.

- **Hôte.** Choisissez cet ordinateur ou invitez-en un autre. L’app affiche alors un code à copier sur l’autre ordinateur, puis vous acceptez sa demande. L’hôte invité prête sa voix et son IA sans pouvoir régler le robot. Il sert le robot même quand sa fenêtre est réduite ou son écran verrouillé.
- **Trajets.** Le réseau de la maison fonctionne sans Internet. Avec Tailscale, la voix peut quitter la maison.
- **Robot absent.** Les retraits d’appareil, de trajet ou de jeu et les installations attendent son retour. Annulez-les tant qu’ils sont en attente. Si le robot refuse un changement, sa raison s’affiche et vous pouvez réessayer. Les autres réglages demandent que le robot réponde.
- **Oublier ce robot.** L’app efface son lien. Si le robot répond, il retire aussi l’accès de cet ordinateur. Sinon, un autre appareil doit le retirer.

### Choisir les jeux

L’onglet « Jeux » règle le jeu du prochain réveil, sa difficulté, ses questions, ses essais et ses indices, sur l’ordinateur ou sur le robot. « Trouver un jeu » ouvre les jeux officiels du dépôt dans le navigateur. « Importer un fichier » lit un fichier signé sans rien envoyer et affiche l’auteur, la version, la compatibilité et la page de signalement éventuelle.

Un remplacement attend la fin de la partie du robot, sauf si vous choisissez « Arrêter et appliquer ». Si le nouveau jeu ne démarre pas, l’ancien reste jouable. Les fichiers des jeux retirés restent dans le dossier `games`. Si la liste des jeux est abîmée, l’app prévient et reprend le jeu fourni. Réimportez les autres.

Chaque version de l’app contient la liste signée des rappels de sécurité et la transmet au robot dès qu’il répond. L’état « en attente » reste affiché jusqu’à sa confirmation.

### Choisir l’ordinateur qui comprend la voix

Par défaut, l’app utilise les moteurs de cet ordinateur et n’a pas besoin de réseau. Un adulte peut choisir un autre ordinateur, sur le réseau de la maison ou par une connexion Tailscale directe entre les deux ordinateurs. Avec Tailscale, la voix peut quitter la maison.

1. Installez Mayoli avec ses moteurs sur les deux ordinateurs et ouvrez les réglages sur chacun.
2. Copiez l’identité de chaque ordinateur sur l’autre.
3. Sur l’ordinateur qui prête ses moteurs, choisissez « Prêter cet ordinateur à un autre » et le réseau, puis enregistrez. Laissez l’app ouverte.
4. Sur l’ordinateur du jeu, choisissez le même réseau, saisissez l’adresse ou le nom de l’autre ordinateur, puis enregistrez.

L’ordinateur prêté écoute sur le port TCP 47151. Il accepte seulement l’identité et le réseau choisis. La voix voyage chiffrée. Si l’hôte disparaît pendant une partie, l’app coupe le micro et attend le même hôte. Elle n’en choisit jamais un autre.

## Vérifier

```sh
cargo test -p mayoli-desktop
```

La Couture 3 exerce la partie, la liaison chiffrée, le son et l’interface sans fenêtre, sans micro et sans modèle. Un test rejoue le scénario de référence du cœur et compare chaque état et chaque action. D’autres pilotent les écrans de l’adulte face à un robot simulé, avec le vrai chiffrement.

Avec les modèles dans `target/models` et les voix synthétiques dans `target/voices`, un test joue aussi avec les vrais moteurs.

```sh
sh crates/host/tests/seam2/fixtures.sh
cargo build -p mayoli-host --features native --bins
cargo test -p mayoli-desktop --features native --test seam3 native
```

## Avant une première version publique

Les fichiers `assets/recalls/key` et `assets/recalls/list` contiennent une clé de développement et une liste vide. Remplacez les deux ensemble par la clé publique de rappel de Mayoli et une liste [signée avec elle](../../crates/modules/README.md#rappels-et-incompatibilités). Ne placez jamais la graine de signature dans le dépôt.

L’app refuse de démarrer quand elle ne peut pas lire la liste de rappels déjà enregistrée. Après ce changement de clé, supprimez donc `games/recalls` dans le dossier de l’app sur chaque ordinateur qui a servi au développement.
