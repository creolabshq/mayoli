# Application mobile Mayoli

L’application Expo configure un robot K151 depuis iOS ou Android : association, Wi-Fi, appareils autorisés, voix, jeux signés et rappels. Le téléphone peut aussi comprendre la voix pour le robot. L’application n’utilise pas le micro du téléphone, ne lance aucun jeu et n’héberge aucune partie en arrière-plan.

## Organisation

| Partie                  | Rôle                                                                                                  |
| ----------------------- | ----------------------------------------------------------------------------------------------------- |
| `src/`                  | Écrans en TypeScript. Ils envoient des commandes et affichent l’état reçu                             |
| `modules/mayoli/`       | Module natif : coffre du système, confirmation de l’adulte, Wi-Fi du robot                            |
| `rust/`                 | Pont UniFFI vers [`mayoli-setup`](../../crates/setup/README.md) : réseau chiffré, signatures, rappels |
| `src/native/generated/` | Types TypeScript produits par `pnpm bindings`, à ne pas modifier à la main                            |

La clé privée, les robots et les changements prévus restent dans le trousseau iOS ou dans un fichier chiffré par Android Keystore. JavaScript ne reçoit jamais la clé.

## Téléphone comme hôte vocal

Dans l’écran « Voix » d’un robot, l’adulte choisit ce téléphone, prépare la voix et l’IA, puis autorise un trajet.

- **Préparer.** L’application affiche la taille des fichiers (1,76 Go), les télécharge ou les importe, puis vérifie leur SHA-256. Elle refuse avant le téléchargement un téléphone dont le processeur est trop ancien. Un téléchargement coupé reprend où il en était. Les fichiers restent hors des sauvegardes du système.
- **Tester.** Le robot envoie une phrase synthétique par la liaison chiffrée, micro coupé. La voix et l’IA doivent répondre ensemble. L’essai sert aussi quand un ordinateur comprend la voix.
- **Jouer.** L’application reste ouverte et garde l’écran allumé. Elle accepte une seule partie à la fois et répond « Hôte déjà occupé » aux autres robots.
- **Joindre.** L’application appelle le robot sur son port voix, 47151. Le téléphone n’ouvre aucun port.
- **Couper.** Verrouiller le téléphone ou quitter l’application coupe la liaison et efface le tour en cours. Le robot garde la partie. Au retour du même téléphone par le même trajet, elle reprend à la même question. Après 60 secondes, il faut un geste sur le robot.
- **Mémoire.** Si la mémoire manque, l’application libère la voix et l’IA et guide l’adulte. Les réglages du robot restent disponibles.

## Préparer

Il faut Node 24, pnpm 9, Rust stable, CMake, Clang avec libclang et, selon le système, Xcode avec CocoaPods ou le SDK Android avec le NDK 27.1.12297006 et un JDK 17. Sur macOS, le libclang de Xcode ou des Command Line Tools convient. Le script trouve aussi le CMake 3.22.1 du SDK Android (`sdkmanager "cmake;3.22.1"`). Android exige la version 10 ou plus, iOS la version 16.4 ou plus.

```bash
cd apps/mobile
pnpm install --frozen-lockfile
```

## Développer

Expo Go ne convient pas, car l’application contient du code natif. Chaque worktree a ses propres ports, caches et dossiers de compilation. Les scripts affichent les ports et ne démarrent aucun simulateur.

```bash
pnpm robot
pnpm ios
pnpm android
pnpm start
```

- `pnpm robot` lance un robot simulé. Tapez `geste` pour obtenir un code, `ordinateur <code>` pour répondre à une invitation comme l’ordinateur du salon, ou `présence` puis `jouer` pour simuler une partie avec cet ordinateur. Il écoute la voix sur le port juste avant l’adresse affichée. Cette adresse convient au simulateur iOS. Sur l’émulateur Android, remplacez `127.0.0.1` par `10.0.2.2`.
- `pnpm ios` produit `target/ios/Build/Products/Debug-iphonesimulator/Mayoli.app`.
- `pnpm android` produit `apps/mobile/android/app/build/outputs/apk/debug/app-debug.apk`.
- `pnpm start` lance Metro au premier plan. L’application de développement (`expo-dev-client`) le trouve à l’ouverture. Arrêtez-le avec `Ctrl+C`, y compris sous Windows.

Les dossiers `ios/` et `android/` sont régénérés à partir de `app.json`. Relancez `pnpm ios` ou `pnpm android` après un changement en Rust, en Swift ou en Kotlin.

### Jouer une partie sans robot

Depuis la racine du dépôt, sur macOS, produisez d’abord les [voix synthétiques](../../crates/host/README.md#desktop-engines-and-tests) avec `sh crates/host/tests/seam2/fixtures.sh`, puis choisissez le téléphone comme hôte et installez le jeu sur le robot simulé. Dans son terminal, tapez `jouer`, puis `dire Thomas-oui`, `dire Thomas-negation` (« Pas un chaton »), `dire Thomas-attends`, `dire Thomas-reprends`, `dire Thomas-phrase-chaton`, `dire Thomas-passe` ou `dire Thomas-arrete`. Le robot affiche la réponse attendue, ce qu’il dit et chaque changement d’état. Le script `fixtures.sh` contient les autres phrases.

Le simulateur iOS calcule beaucoup plus lentement qu’un Mac. Ses durées ne disent rien d’un vrai téléphone.

## Vérifier

```bash
pnpm bindings
git diff --exit-code src/native/generated
pnpm types
pnpm lint
pnpm test
```

## Signer

Gardez les clés, profils et mots de passe hors du dépôt.

**iOS.** Activez la capacité « Hotspot Configuration » sur l’identifiant `ch.creolabs.mayoli`, puis créez le profil. Sans elle, Xcode refuse de signer. Dans l’application, si le téléphone ne trouve pas le Wi-Fi du robot, l’adulte le rejoint dans les réglages du téléphone.

```bash
MAYOLI_IOS_TEAM=… MAYOLI_IOS_PROFILE=… pnpm ios --release --device
```

**Android.** Gradle lit la clé de signature dans l’environnement.

```bash
env ORG_GRADLE_PROJECT_android.injected.signing.store.file=/chemin/cle.jks \
  ORG_GRADLE_PROJECT_android.injected.signing.store.password=… \
  ORG_GRADLE_PROJECT_android.injected.signing.key.alias=… \
  ORG_GRADLE_PROJECT_android.injected.signing.key.password=… \
  pnpm android --release
```

## Apparence

Les écrans utilisent Fredoka et Nunito sous licence SIL OFL 1.1. Les gris de `src/theme.ts` sont neutres. L’icône et les couleurs de la marque restent hors du dépôt. Un test vérifie les contrastes.
