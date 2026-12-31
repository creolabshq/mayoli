# Application mobile Mayoli

L’application Expo configure un robot K151 depuis iOS ou Android : association, Wi-Fi, appareils autorisés, voix, jeux signés et rappels. Elle n’utilise pas le micro du téléphone, ne lance aucun jeu et ne fait rien en arrière-plan.

Le téléphone comme hôte vocal relève du [ticket #59](https://github.com/creolabshq/mayoli/issues/59).

## Organisation

| Partie                  | Rôle                                                                                                  |
| ----------------------- | ----------------------------------------------------------------------------------------------------- |
| `src/`                  | Écrans en TypeScript. Ils envoient des commandes et affichent l’état reçu                             |
| `modules/mayoli/`       | Module natif : coffre du système, confirmation de l’adulte, Wi-Fi du robot                            |
| `rust/`                 | Pont UniFFI vers [`mayoli-setup`](../../crates/setup/README.md) : réseau chiffré, signatures, rappels |
| `src/native/generated/` | Types TypeScript produits par `pnpm bindings`, à ne pas modifier à la main                            |

La clé privée, les robots et les changements prévus restent dans le trousseau iOS ou dans un fichier chiffré par Android Keystore. JavaScript ne reçoit jamais la clé.

## Préparer

Il faut Node 24, pnpm 9, Rust stable et, selon le système, Xcode avec CocoaPods ou le SDK Android avec le NDK 27.1.12297006 et un JDK 17. Android exige la version 10 ou plus, iOS la version 16.4 ou plus.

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

- `pnpm robot` lance un robot simulé. Tapez `geste` pour obtenir un code, ou `ordinateur <code>` pour répondre à une invitation comme l’ordinateur du salon. L’adresse affichée convient au simulateur iOS. Sur l’émulateur Android, remplacez `127.0.0.1` par `10.0.2.2`.
- `pnpm ios` produit `target/ios/Build/Products/Debug-iphonesimulator/Mayoli.app`.
- `pnpm android` produit `apps/mobile/android/app/build/outputs/apk/debug/app-debug.apk`.
- `pnpm start` lance Metro au premier plan. L’application de développement (`expo-dev-client`) le trouve à l’ouverture. Arrêtez-le avec `Ctrl+C`, y compris sous Windows.

Les dossiers `ios/` et `android/` sont régénérés à partir de `app.json`. Relancez `pnpm ios` ou `pnpm android` après un changement en Rust, en Swift ou en Kotlin.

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
