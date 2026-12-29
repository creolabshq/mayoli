# Ajouter de nouvelles règles sans reflasher le StackChan

Étude pour [Quels mécanismes permettent d’ajouter de nouvelles règles sans reflasher le StackChan ?](https://github.com/creolabshq/mayoli/issues/37)

Carte de référence — [Mayoli V1 — Cadrer le premier jeu vocal sur StackChan et les applications](https://github.com/creolabshq/mayoli/issues/32)

Étude documentaire du 29 décembre 2026. Aucun essai sur appareil ni réseau réel.

**Oui, si le firmware comprend déjà les événements et les actions nécessaires.** Une table de transitions suffit pour l’essai ci-dessous. L’application de l’adulte peut l’installer sur le K151 ou sur un appareil qui reste présent pendant la partie.

Changer les questions renouvelle le **contenu**. Un **nouveau jeu** peut changer qui commence, la réponse attendue et la condition de fin. Une opération absente du moteur oblige à mettre à jour l’appareil qui l’exécute. Si c’est un nouveau pilote du robot, il faudra alors changer le firmware.

## Trois mécanismes possibles

| Mécanisme | Apport | Limites et contrôles |
| --- | --- | --- |
| Règles déclaratives bornées | Une table donne, pour chaque état et événement, une condition, des effets et l’état suivant. | Seules les opérations prévues sont disponibles. Limiter états, compteurs, effets et transitions par événement. Le [modèle d’exécution SCXML du W3C](https://www.w3.org/TR/scxml/#AlgorithmforSCXMLInterpretation) permet des enchaînements infinis. |
| Interpréteur borné | Un programme calcule un score ou compare des séquences difficiles à décrire par une table. | Plafonner la taille du programme, la [mémoire et les piles](https://github.com/wasm-micro-runtime/wasm-micro-runtime/blob/main/doc/memory_tune.md), la durée et les sorties. [WAMR propose un exemple ESP32-S3](https://components.espressif.com/components/espressif/wasm-micro-runtime/versions/2.4.0/examples/esp-idf?language=en). Son [compteur d’instructions](https://github.com/wasm-micro-runtime/wasm-micro-runtime/blob/main/doc/build_wamr.md#instruction-metering) est désactivé par défaut et réservé aux interpréteurs. |
| Module sur un hôte local | L’ordinateur ou le téléphone exécute la table ou le programme. Le robot transmet les événements et vérifie les actions reçues. | Le K151 économise la mémoire du module. Chaque tour dépend de la liaison. Suspendre la partie à la coupure et écarter les réponses tardives ou en double. |

Le format et le lieu d’exécution sont deux choix distincts. Le robot peut exécuter des règles embarquées et confier la voix à un autre appareil. Voir [Comment écouter et comprendre une réponse libre d’enfant en français sans service distant ?](https://github.com/creolabshq/mayoli/issues/35)

## Ce qu’on peut reprendre

**OpenCode** accepte des [paquets à version fixe ou des répertoires locaux](https://opencode.ai/docs/plugins/). Pour un paquet mis à jour automatiquement, la version précédente reste active si le chargement échoue. Côté [serveur](https://opencode.ai/docs/build/plugins/server), `Plugin.define` déclare un identifiant et `setup(ctx)`. La [partie graphique expérimentale](https://opencode.ai/docs/build/plugins/gui) déclare `id`, `version`, `entry`, `capabilities` et le contrat visé (`contract`, par exemple `1.22`) dans `plugin.toml`. Elle redemande l’accord pour les droits déclarés, dont le micro et le réseau, si l’empreinte des fichiers change. Ce contrôle ne décrit pas l’isolation du serveur.

**Darkline** importe un [paquet TOML ou des fichiers sélectionnés](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/apps/desktop/src/plugins/import.rs#L1-L5), dont `plugin.toml` et `main.js`. Son [manifeste](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/crates/plugins/src/manifest.rs#L176-L228) distingue la version du module et celle de l’API, [fixée à 1](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/crates/plugins/src/manifest.rs#L26-L29). Le [moteur](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/crates/plugins/src/engine.rs#L20-L57) filtre l’événement, exécute un [sous-ensemble borné de JavaScript](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/crates/js/src/plugin.rs#L1-L107) et valide les effets. Il plafonne le tas à 2 Mio, exige [exactement les droits déclarés](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/crates/plugins/src/lib.rs#L57-L65) et [interdit le réseau](https://anoma.ly/darkline/security/). L’[application](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/apps/desktop/src/plugins/mod.rs#L202-L263) distingue désactivation et retrait, mais refuse un identifiant déjà installé. Le remplacement reste à concevoir pour Mayoli.

## Contraintes par plateforme

**K151.** [M5Stack](https://docs.m5stack.com/en/StackChan/) annonce 16 Mo de flash et 8 Mo de PSRAM. L’[ESP32-S3](https://www.espressif.com/products/socs/esp32-s3) a 512 Ko de SRAM interne. Ces capacités ne donnent pas la mémoire libre. Les [descripteurs DMA](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-guides/external-ram.html) doivent rester en mémoire interne. Vérifier la place pour deux versions dans une [partition de données](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-guides/partition-tables.html). Mesurer séparément le [minimum libre et le plus grand bloc disponible](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/system/heap_debug.html) en SRAM et PSRAM au chargement puis avec voix, écran et Wi-Fi actifs.

**Ordinateur.** L’application Rune pourrait héberger les règles sur macOS, Linux et Windows. Pour un module WebAssembly, limiter les [fonctions accessibles](https://docs.wasmtime.dev/security.html) et [interrompre les calculs trop longs](https://docs.wasmtime.dev/examples-interrupting-wasm.html).

**Web.** Adapter les accès aux fichiers et les tâches parallèles pour [compiler en WebAssembly](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html) le même cœur Rust que sur ordinateur et K151. Un [Web Worker peut appeler `fetch`](https://fetch.spec.whatwg.org/#fetch-method). [Darkline y charge son moteur](https://github.com/anomalyco/darkline/blob/ce78c30703c3e294a4f4ed9b4dc14ca6a16caf54/crates/plugins/src/web.rs#L1-L6), qui filtre les échanges avec le script. Le [micro](https://www.w3.org/TR/mediacapture-streams/#dom-mediadevices-getusermedia) exige un contexte sécurisé et une autorisation. [Chrome](https://developer.chrome.com/release-notes/142) peut demander un accord distinct pour joindre un service local.

**App Store.** [Apple, § 2.5.2 et 4.7](https://developer.apple.com/app-store/review/guidelines/) interdit en principe le code téléchargé qui change les fonctions de l’application. Pour les mini-jeux HTML5/JavaScript et extensions admissibles, l’éditeur reste responsable. Il doit notamment modérer le contenu, fournir un index avec liens universels et restreindre l’accès selon l’âge. Exposer des API natives requiert l’accord préalable d’Apple. Partager des données ou des permissions exige le consentement explicite de l’utilisateur à chaque fois.

**Google Play.** La [règle de distribution](https://support.google.com/googleplay/android-developer/answer/16559646?hl=en) interdit à l’application de se mettre à jour hors Play ou de télécharger ailleurs du code exécutable comme DEX, JAR ou `.so`. L’exception vise les interpréteurs ou machines virtuelles avec accès indirect aux API Android. Les règles de Play restent applicables au code chargé.

**Application mobile.** Distinguer le transfert au robot de l’exécution sur le téléphone. Aucun format ne garantit l’admission en boutique. Le transfert seul n’exige pas le micro du téléphone. Si l’application capte elle-même le son, demander l’autorisation sur [iOS](https://developer.apple.com/documentation/avfoundation/requesting-authorization-to-capture-and-save-media) et [Android](https://developer.android.com/media/platform/mediarecorder). Pour accéder au réseau local, [iOS](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) demande une justification. [Android 17](https://developer.android.com/privacy-and-security/local-network-permission) impose `ACCESS_LOCAL_NETWORK` pour un accès général si l’application cible l’API 37 ou plus.

## Contrat à essayer pour Mayoli

1. **Installer.** L’hôte vérifie [la signature de l’éditeur et les empreintes](https://developer.android.com/privacy-and-security/risks/dynamic-code-loading), la taille, l’identifiant, la version et la compatibilité de l’API. Il refuse les droits inconnus et lie l’accord de l’adulte à l’empreinte du paquet.
2. **Jouer.** Le cœur Rust transmet un état et un événement comme `réponse(chat)` ou `incertain`. Il contrôle le nouvel état et chaque effet, par exemple prononcer une réplique connue. L’hôte garde le micro, les transcriptions libres et le réseau hors de portée du module.
3. **Remplacer.** Préparer la nouvelle version à part. Basculer en une seule opération entre deux parties. En cas d’échec, restaurer la dernière version validée encore autorisée avec une sauvegarde compatible. Refuser tout [retour forcé à une version obsolète](https://theupdateframework.io/docs/security/).
4. **Retirer.** La désactivation coupe les droits et invalide les réponses en attente. La désinstallation supprime les copies du module et propose d’effacer les sauvegardes.

## Comment le prouver avec un seul vrai jeu

Figer les binaires avant d’écrire deux versions d’un petit module de test. Garder les mêmes sons et les deux mêmes animaux. Rejouer les événements reconnus `chat → chien → chat`.

| Version | Ordre des tours et réponse attendue | Fin attendue |
| --- | --- | --- |
| A | Mayoli dit « chat », attend sa répétition, puis fait de même avec « chien ». | Après deux réponses, quel que soit le résultat. |
| B | L’enfant nomme un animal. Mayoli nomme l’autre. L’enfant doit redonner les deux dans l’ordre inverse. | Dès que la paire est correcte, ici au troisième mot. |

B garde le premier mot et attend les deux mots suivants avant de les comparer. Avec `chat → chat → chien`, elle doit redemander la paire en conservant le premier animal. Un événement `incertain` demande une précision et laisse l’état intact. A ignore tout événement après la fin.

**Vérification logique en mémoire.** Sur les huit suites de trois mots possibles avec ces deux animaux, A termine toujours au deuxième mot. B termine au troisième uniquement pour `chat → chien → chat` et `chien → chat → chien`. Une nouvelle tentative avec la bonne paire permet de terminer après un échec. Ce contrôle vérifie la cohérence des règles. Le chargement sur les trois cibles reste à essayer.

### Essai d’installation à prévoir

1. Installer A depuis l’application. Interrompre le transfert de B puis essayer un paquet trop gros, une API incompatible et un droit interdit. A doit rester jouable.
2. Installer B sans modifier le moteur. Seuls le paquet de données et son état d’activation changent. Comparer les traces sur K151 et dans les deux mini-apps. Vérifier avant et après les empreintes des hôtes et de l’[image active du robot](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/storage/partition.html) avec `esp_partition_get_sha256` sur le K151. Les binaires doivent rester identiques.
3. Restaurer A et retrouver sa fin au deuxième mot. Retirer le module puis rejouer le seul vrai jeu.

Le choix des règles, des droits et du lieu d’exécution se poursuit dans [Qu’est-ce qu’un module de jeu peut décider et demander à Mayoli ?](https://github.com/creolabshq/mayoli/issues/42)
