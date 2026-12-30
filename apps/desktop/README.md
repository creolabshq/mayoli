# Mayoli sur ordinateur

Cette mini-app joue au quiz [Les bébés animaux](../../modules/bebes-animaux/README.md) sans robot. Elle utilise le même cœur Rust et le même fichier signé que le [banc K151](../k151/README.md).

## Jouer

- **Commencer ou reprendre** : clic, toucher ou Entrée sur le personnage.
- **Faire une pause** : dire « attends » à Mayoli.
- **Arrêter** : bouton « Arrêter » ou Échap, à tout moment, même sans hôte.
- **Repères** : un micro barré (micro coupé), un visage souriant (Mayoli écoute), un visage avec deux barres (en pause, Mayoli écoute). Ils sont fixes et se distinguent sans lire et sans couleur.

Le micro s’ouvre seulement après l’affichage du repère d’écoute. Masquer ou réduire la fenêtre, verrouiller l’écran ou mettre l’ordinateur en veille coupe le micro et efface l’échange. Au retour, un geste est nécessaire. Fermer la fenêtre efface la partie.

## Compiler et lancer

Il faut Rust 1.99 ou plus récent. Sous Linux, installez aussi `libasound2-dev` et `pkg-config`.

```sh
cargo run -p mayoli-desktop
```

Cette commande ouvre l’interface sans moteur vocal. Pour jouer hors ligne avec l’hôte intégré, préparez les [outils natifs et les trois modèles](../../crates/host/README.md#desktop-engines-and-tests), puis compilez les deux moteurs à côté de l’app.

```sh
cargo build --release -p mayoli-host -p mayoli-desktop --features mayoli-desktop/native --bins
target/release/mayoli
```

L’app lit les modèles dans un seul dossier. Leur préparation depuis l’app relève de [#55](https://github.com/creolabshq/mayoli/issues/55).

| Système | Dossier des modèles |
| --- | --- |
| macOS | `~/Library/Application Support/Mayoli/models` |
| Windows | `%USERPROFILE%\AppData\Local\Mayoli\models` |
| Linux | `~/.local/share/mayoli/models` |

Pour distribuer l’app, placez `mayoli-whisper` et `mayoli-luth` à côté de `mayoli`. Une app macOS doit déclarer `NSMicrophoneUsageDescription`, par exemple avec l’option `--mic` de `rune bundle`. Joignez les licences des polices, [Fredoka](assets/fonts/Fredoka-OFL.txt) et [Nunito](assets/fonts/Nunito-OFL.txt).

## Réglages de l’adulte

Le système demande d’abord l’identité de l’adulte : Touch ID ou mot de passe sous macOS, Windows Hello ou mot de passe sous Windows, polkit sous Linux. Sous Linux, installez une fois la règle fournie.

```sh
sudo install -Dm644 apps/desktop/linux/ch.creolabs.mayoli.policy /usr/share/polkit-1/actions/ch.creolabs.mayoli.policy
```

Les réglages restent dans le trousseau du système. Ils se ferment quand la fenêtre disparaît. Si Mayoli ne peut pas les lire, il joue avec cet ordinateur et affiche un avertissement.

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

La Couture 3 exerce la partie, la liaison chiffrée, le son et l’interface sans fenêtre, sans micro et sans modèle. Un test rejoue le scénario de référence du cœur et compare chaque état et chaque action.

Avec les modèles dans `target/models` et les voix synthétiques dans `target/voices`, un test joue aussi avec les vrais moteurs.

```sh
sh crates/host/tests/seam2/fixtures.sh
cargo build -p mayoli-host --features native --bins
cargo test -p mayoli-desktop --features native --test seam3 native
```
