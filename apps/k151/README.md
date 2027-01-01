# Banc StackChan K151

**Avant toute écriture, suivre [la procédure de retour et de sauvegarde](RECOVERY.md).**
Sur un premier K151, les deux lectures de la flash et les deux zéros des servos
ont été vérifiés. Aucun flash de Mayoli, essai mécanique ou retour constructeur
n’a encore été réalisé. Les mesures en fonctionnement et la lisibilité restent à vérifier.

Le banc de [#56](https://github.com/creolabshq/mayoli/issues/56) fait jouer un
scénario court au vrai `mayoli-core` sans hôte connecté. Le cœur choisit les
répliques, valide les propositions simulées et décide quand ouvrir le micro.
Les tests hôte remplacent la carte via `Board`. Seul `firmware/` exige Xtensa.
Il compile le cœur sans options par défaut et utilise `std` pour ESP-IDF 6.1.1.

## Accès et voix sur le banc

`Bench::start` signale `Ready` sans accorder de trajet. Au lancement explicite
d’un essai, `src/host.rs` simule en mémoire un premier appareil de configuration,
son code à usage unique et sa réauthentification. Il sélectionne cet appareil
fictif comme hôte et autorise uniquement son trajet LAN à la révision courante
de `Access`. Il signale ensuite sa présence par `HostReady`. Une reconnexion
confirme seulement la présence du même hôte sur le même trajet.

Ce scénario de [#50](https://github.com/creolabshq/mayoli/issues/50) ne crée
aucun droit sur un appareil réel. Aucun accord positif ne va en NVS.
Le banc vérifie la destination de chaque écoute et requête. La source des
propositions est l’hôte simulé. Le Wi-Fi reste en balayage passif.
Le banc ne conserve et ne transmet aucun son capturé. Seule une commande
de pause simulée peut attendre la fermeture du micro. `StopSending` et
`ClearExchange` l’annulent. [`mayoli-host`](../../crates/host/README.md) et
ses moteurs vocaux restent sur l’hôte. Les essais réseau avec un hôte
authentifié relèvent de [#57](https://github.com/creolabshq/mayoli/issues/57).

## Liaison avec les appareils de la maison

[`mayoli-setup`](../../crates/setup/README.md) tient les droits, le code affiché, l’hôte et les jeux du robot. Son `Service` répond aux
appareils de l’adulte sur le port 47152. L’option `link` ajoute `src/robot.rs`, la [liaison vocale](../../crates/host/README.md#voice-line-of-the-robot)
du même robot sur le port 47151. Créez un seul `VoiceLine` et appelez `serve` pour chaque connexion. Il accepte un hôte à la fois,
raccroche à la fin de la partie ou après six secondes de silence, et transmet les tours de `Robot::ask` et l’essai de la voix.
Une interruption raccroche aussi, pour que l’hôte arrête son calcul. Il rappelle aussitôt. Un tour sans réponse s’arrête après 60 secondes.
La [mini-app](../desktop/README.md), l’app mobile et le robot simulé de `pnpm robot` utilisent les deux avec le vrai chiffrement. Le firmware ne les active pas encore.

[#57](https://github.com/creolabshq/mayoli/issues/57) doit encore ajouter :

- un `Board` pour l’écran, le Wi-Fi, le son et l’enregistrement en mémoire flash ;
- la capture du micro, à donner à `Robot::ask` ;
- la vérification du trajet. Le robot croit aujourd’hui le trajet qu’annonce l’hôte authentifié, car une passerelle Tailscale masque l’adresse d’origine ;
- le point d’accès Wi-Fi temporaire, son mot de passe et l’affichage du code.

## Compiler sans robot

Depuis la racine, `cargo test -p mayoli-k151` exerce le banc et le rendu 320 × 240.
Pour le binaire, prévoir Rustup, [espup](https://github.com/esp-rs/espup),
Git, Python 3.12 avec venv, CMake, Ninja, les [prérequis ESP-IDF](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/get-started/linux-macos-setup.html),
eSpeak NG, FFmpeg et esptool 5 dans le PATH. Utiliser un shell dédié au worktree.
Le premier build télécharge les outils et composants manquants.

```bash
set -e
cargo fmt --manifest-path apps/k151/firmware/Cargo.toml -- --check
export BENCH="$PWD/target/k151-tools"
mkdir -p "$BENCH"
export CARGO_HOME="$BENCH/cargo" XDG_CACHE_HOME="$BENCH/cache"
export PIP_CACHE_DIR="$BENCH/pip" ESP_COMPONENTS_CACHE_PATH="$BENCH/components"
export IDF_TOOLS_PATH="$BENCH/idf-tools" ESP_IDF_TOOLS_INSTALL_DIR="custom:$BENCH/idf-tools"
export PATH="$CARGO_HOME/bin:$PATH"
cargo +stable install ldproxy --version 0.3.5 --locked
export HOME="$BENCH" RUSTUP_HOME="$BENCH/rustup"
unset IDF_PATH IDF_PYTHON_ENV_PATH CARGO_TARGET_DIR
espup install --std --targets esp32s3 --toolchain-version 1.100.0.0 --export-file "$BENCH/export-esp.sh"
source "$BENCH/export-esp.sh"
cd apps/k151/firmware
cargo +esp build --release --locked
cargo +esp clippy --release --locked --all-targets -- -D warnings
dir=target/xtensa-esp32s3-espidf/release
esptool --chip esp32s3 elf2image --flash-size 16MB --flash-mode dio --flash-freq 80m \
    -o "$dir/mayoli.bin" "$dir/mayoli-k151-firmware"
esptool --chip esp32s3 image-info "$dir/mayoli.bin"
test "$(wc -c < "$dir/mayoli.bin")" -le $((0x4f0000))
```

Avec ESP-IDF v6.1.1 déjà activé **dans ce worktree**, conserver son `IDF_PATH`
et son environnement Python, puis choisir `ESP_IDF_TOOLS_INSTALL_DIR=fromenv`
avant Cargo. C’est le montage utilisé pour la vérification. Conserver les deux
fichiers de verrouillage du firmware. `esp-idf-sys` 0.39.0 utilise encore
`libc::flock` sur ESP-IDF. Le verrouillage retient `libc` 0.2.191 et
`rustix` 1.1.6. Réessayer la compilation Xtensa à chaque mise à jour.

Garder `CONFIG_BSP_ERROR_CHECK=n` pour que les erreurs d’alimentation LCD
remontent au banc. Le BSP 4.1.0 inverse les types de retour dans
[`bsp_io_expander.c`](https://github.com/espressif/esp-bsp/blob/299f29dc50455c5d696f576ff69d82d09c5c0e33/bsp/m5stack_core_s3/src/bsp_io_expander.c)
et [`bsp_feature_en.c`](https://github.com/espressif/esp-bsp/blob/299f29dc50455c5d696f576ff69d82d09c5c0e33/bsp/m5stack_core_s3/src/bsp_feature_en.c).
CMake limite les deux en-têtes correctifs de `board/` à ces fichiers.
Réexaminer ces corrections à la prochaine mise à jour du BSP.

`mayoli.bin` contient uniquement l’application. Le contrôle de taille utilise
un slot M5Stack de référence de 5 056 Kio. Pour ce profil QIO,
[ESP-IDF génère un en-tête DIO](https://github.com/espressif/esp-idf/blob/v6.1.1/components/esptool_py/Kconfig.projbuild#L76-L89).
Conserver `CONFIG_ESPTOOLPY_FLASHMODE_QIO=y` dans le SDK. Vérifier avec
`image-info` que le mode, la capacité et la fréquence de l’en-tête correspondent
au chargeur et aux applications sauvegardées. Comparer la taille arrondie au
secteur à celle du slot dans la table **lue sur le robot**. Arrêter en cas d’écart.
Ne pas installer le chargeur ou la table générés par ESP-IDF.

## Ce que mesure le build

Avec eSpeak NG 1.52.0 en français à 150 mots/minute et FFmpeg 8.0.1,
`build.rs` produit du PCM mono signé 16 bits, 16 kHz, à partir de `reply_text`.
Les clips restent dans la partition applicative. Leurs tailles varient avec
les synthétiseurs. Cette sélection couvre le scénario du banc.

| Réplique du cœur | Octets |
| --- | ---: |
| 1 · réveil | 61 272 |
| 2 · proposition du jeu | 49 978 |
| 3 · consignes | 237 620 |
| 5 · pause | 95 962 |
| 6 · reprise | 34 260 |
| 7 · arrêt | 51 770 |
| 15 · hôte indisponible | 115 680 |
| 16 · coupure | 178 804 |
| 17 · geste demandé | 95 218 |
| 1001 · question sur le chat | 66 212 |
| **PCM embarqué** | **986 776** |
| **Image applicative de référence, PCM inclus** | **2 176 320** |

## Essais sur carte à effectuer après autorisation

Isoler le banc des conversations. Utiliser un son synthétique extérieur à niveau
modéré et une alimentation stable. Retirer la microSD. Ouvrir uniquement le
port USB Serial/JTAG réservé au robot. Les commandes sont des caractères ASCII
minuscules. Envoyer `r`, `f`, `s` et `m` entre les essais. Aucun essai ne démarre seul.

1. Comparer les journaux du FT6336U et du [BSP CoreS3 4.1.0](https://github.com/espressif/esp-bsp/blob/299f29dc50455c5d696f576ff69d82d09c5c0e33/bsp/m5stack_core_s3/src/bsp_display.c#L36-L109)
   à la révision physique. `0x10` correspond à ILI9342C, `0x12` à ILI9342E.
   Interrompre en cas d’erreur, de repli du BSP sur C, d’inversion ou de mauvais
   cadrage. Le BSP pilote les rails AXP2101 et l’expandeur AW9523.
   Le PY32 commande VM_EN, coupé au démarrage.
2. Envoyer `r` pour **Réduire les animations** (valeur par défaut). Redémarrer
   et vérifier `reduced=true`. La NVS `mayoli/reduce` conserve ce choix.
   Les repères restent fixes dans les deux modes. La réduction supprime
   les mouvements de tête facultatifs. `m` doit être refusé.
3. Envoyer `s` pour l’essai immobile. Dans les 30 s, toucher brièvement la tête
   (Si12T, 40 ms à moins de 1 s) et relâcher. Écouter l’invitation, les consignes,
   la question et la pause. La capture suit la fin de lecture **et** le transfert
   complet du repère à l’écran, confirmé par le pilote SPI pour chaque bande.
   Le banc simule « oui » puis « pause » après deux fenêtres de 3 s.
   Chacune commence une fois le DMA amorcé et le micro prêt.
   Le cœur compte les 30 s dès l’entrée en pause, annonce comprise.
   Le banc lui transmet le temps monotone par `TimeAdvanced`, même en silence
   et entre l’amorçage et l’ouverture du micro. Vérifier encore l’écoute à 29 s
   et le micro coupé à 30 s. Mesurer sur carte le délai réel de coupure.
4. Si l’essai est complet, le son audible sans perte et la calibration vérifiée,
   dégager les deux axes. Envoyer `f` puis `m`. Refaire le même geste.
   Le banc exige un essai immobile valide depuis le démarrage. Il lit les deux
   zéros NVS sans valeur de secours. Il exige 410 à 590 pour la rotation et
   1 à 728 pour l’inclinaison afin de garder les limites du banc entre 0 et
   1 000. Ne jamais modifier les zéros pour passer ce contrôle.
   Au premier mouvement, il alimente les servos et demande deux petits
   allers-retours successifs de 5° sur UART1, en inclinaison pendant les
   consignes puis en rotation pendant la réplique de pause. Vérifier le retour
   à la position de départ. Le banc contrôle les limites de l’aller et du retour avant
   de partir, puis la charge et la position. Pendant la mise sous tension
   et les mouvements, tout contact sur la tête interrompt immédiatement
   l’essai sans retirer les accords.
   Il refuse le mode roue libre à limites nulles. Il ne modifie ni les limites
   en EEPROM ni les zéros. Couper l’alimentation au premier signe de blocage.
   Revenir à `r` après les essais.
5. Dans des essais séparés, maintenir la tête 1 s dès l’invitation initiale,
   pendant les consignes puis pendant l’écoute. Vérifier qu’un nouveau
   toucher ne relance rien avant une nouvelle commande. Toucher
   **l’écran** sans réseau, pendant l’amorçage du micro puis pendant
   l’écoute. Cette commande distincte arrête
   le banc, coupe les moteurs et le son, puis écrit et relit le masque nul
   `mayoli/voice_routes` (réseau local et Tailscale). Une panne de repère
   impose aussi l’arrêt. Si le pilote ne confirme pas la coupure du micro,
   le banc réessaie et n’affiche le micro barré qu’après confirmation.
   Recontrôler le masque après redémarrage sur une nouvelle copie privée
   de la NVS avec `nvs_tool.py`.
6. À la distance réelle de jeu, dans plusieurs éclairages, faire identifier
   dans le désordre **micro barré** (coupé), **yeux et sourire** (écoute)
   et **yeux et deux barres** (pause avec écoute). Tester sans son, lecture,
   couleur ou mouvement, avec chaque réglage. Noter distance, angle, contraste
   mesuré (cible ≥ 3:1) et confusions. Refaire le contrôle après redémarrage.

### Coupures et incidents simulés

Utiliser des essais immobiles séparés. Une coupure ou une commande de pause
invalide la série pour le calcul des budgets et l’autorisation des moteurs.

- Envoyer `d` avant le geste de réveil. Vérifier le message d’indisponibilité
  et le micro coupé. Envoyer `h` pour confirmer la présence de l’hôte.
  La proposition de jeu doit suivre sans autre geste.
- Pendant l’écoute, envoyer `d`. Vérifier l’arrêt du micro et le message
  de coupure. Renvoyer `h` après 59 s, puis après 60 s dans un autre essai.
  Au premier retour, écouter la reprise et la question. Au second, vérifier
  que le micro reste coupé jusqu’au geste de tête. Tester aussi le retrait
  vocal par l’écran avant de renvoyer `h`. Il doit rester définitif pour cet essai.
- Pendant l’écoute de pause, `c` simule « reprends » et `a` simule « arrête ».
  Seul le cœur valide la commande pour l’écoute en cours. Vérifier que la
  reprise conserve la question et que l’arrêt termine le jeu.
- Envoyer `x` pour simuler une copie imprévue. Vérifier l’alerte adulte sur USB,
  l’arrêt du banc et le même masque nul qu’après un retrait. Toute panne
  du repère d’écoute déclenche aussi une alerte. Le banc ne signale jamais
  automatiquement `ProtectionRestored`. Vérifier localement la correction
  avant tout redémarrage et demander un nouvel accord avant un nouvel essai.

## Relevés à publier

Sur la copie du premier K151, le pilote de stockage exécuté sur hôte reconnaît
un conteneur constructeur de **2 298 029 octets**. Les **1 896 275 octets**
hors conteneur restent réservés. La partition `assets` offre donc **0 octet**
aux jeux dans cette configuration. L’autre slot OTA contient une application
constructeur. Relever les mêmes compteurs sur carte.

Conserver la révision de carte, le commit, la source d’alimentation et le mode.
Répéter les essais sur batterie. Publier les pires valeurs en octets, sans
identifiant de carte, audio, SSID ou image mémoire.

| Relevé sur K151 | `s` immobile | `m` avec servos |
| --- | --- | --- |
| Interne 8 bits, minimum libre / plus grand bloc | non mesuré | non mesuré |
| Interne DMA, minimum libre / plus grand bloc | non mesuré | non mesuré |
| PSRAM 8 bits, minimum libre / plus grand bloc | non mesuré | non mesuré |
| Marge de pile, trames reçues, crête, pertes RX / TX, scans Wi-Fi | non mesuré | non mesuré |
| Échantillons pendant un mouvement avec lecture audio (`overlap`) | sans objet | non mesuré |
| Format et occupation de `assets`, espace pour deux versions, budget Wasm validé | non mesuré | non mesuré |

- Le banc ouvre une [fenêtre de mesure du tas](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/api-reference/system/heap_debug.html)
  par essai. `min_free` vient du minimum ESP-IDF par capacité. `largest` est
  le minimum des plus grands blocs contigus échantillonnés à chaque tour.
  Ne pas additionner ces mémoires qui se recouvrent. `stack` indique la marge
  minimale de la tâche principale depuis son démarrage.
- `overlap` compte les relevés pendant les déplacements commandés, avec
  lecture PCM en cours. L’essai moteur exige un compteur positif et le
  retour confirmé des deux axes. Vérifier le mouvement et le son ensemble.
  Le repère reste fixe sur l’écran allumé. Ce relevé ne qualifie ni un
  rafraîchissement SPI pendant le mouvement ni une capture en mouvement.
- L’écran utilise une bande DMA de 20 lignes. Le Wi-Fi effectue des balayages
  passifs en boucle, sans association. `scans` compte les succès depuis le
  réveil par geste. Un échec de relance invalide la série. Refaire les
  mesures avec un hôte connecté et des reconnexions pour [#57](https://github.com/creolabshq/mayoli/issues/57).
- Le bus I²S utilise six blocs stéréo de 10 ms par sens. TX fournit l’horloge
  par du silence pendant RX. Le micro ES7210 est coupé pendant la lecture
  sur AW88298. `frames` et `peak` indiquent le nombre de trames et la crête
  absolue en unités PCM. Les tampons de capture sont effacés. `rx_lost` et
  `tx_lost` comptent les débordements de file et transferts courts ou en erreur.
  Ils ne détectent pas tous les défauts acoustiques. Vérifier aussi à l’oreille.
  L’essai exige une pause terminée, un scan réussi, un signal non nul et zéro perte.

## Plafonds initiaux à confronter aux mesures

- `assets=packed` désigne le conteneur du [firmware M5Stack](https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/repos.json).
  Le pilote vérifie longueur, somme, table et préfixes des fichiers.
  Comparer `used` (en-tête inclus) et `outside` aux mesures de la
  [copie en lecture seule](RECOVERY.md#identifier-les-ressources-dusine-sur-la-copie).
  Les deux zones restent réservées. `package_space=0` tant qu’aucun espace
  indépendant n’a été qualifié. `unsupported_or_unreadable` signale un
  format inconnu ou une erreur de lecture et interdit aussi tout budget de paquet.
- Uniquement sur un vrai volume `assets=spiffs`, `package_space` vaut le
  total SPIFFS moins l’occupation. Si la validation du conteneur échoue,
  le pilote exige un montage et une mesure SPIFFS réussis avant de publier
  un espace disponible. Il refuse toute écriture et
  tout effacement, y compris les réparations au montage. Sur 4 Mio,
  réserver 1 Mio pour la [marge SPIFFS](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/api-reference/storage/spiffs.html)
  et 256 Kio pour les métadonnées et les mises à jour. Diviser le reste positif
  par deux, plafonné à **1 Mio par version**, ressources et signature comprises.
  Aucun paquet n’est écrit par le banc. Vérifier ensuite la coexistence et le
  retour à la version précédente sans sacrifier les ressources d’usine.
- Pour [#52](https://github.com/creolabshq/mayoli/issues/52), essayer **64 Kio**
  de mémoire linéaire, **5 ms** par appel et **1 Kio** de sortie uniquement
  s’il reste 32 Kio internes, un bloc DMA de 8 Kio, 512 Kio libres en PSRAM
  et un bloc PSRAM de 256 Kio. Sinon le banc propose zéro pour Wasm.
  Pour [#57](https://github.com/creolabshq/mayoli/issues/57), convertir les
  5 ms en `Limits::fuel` avec le programme le plus lent mesuré sur la carte.
  Compter la création de la page mémoire, que `fuel` ne limite pas. Passer
  `fuel: 0` quand le banc propose zéro. Mesurer aussi la pile et le coût de
  l’interpréteur. Sur un Linux 32 bits, le pire programme de 8 Kio essayé
  demande 420 Kio à la vérification et en garde 350 tant que le jeu est chargé.
  Une mise à jour cumule le jeu actif et le candidat. Les 512 Kio ci-dessus
  ne suffisent donc pas dans le pire cas.
- Retenir le plus petit budget des essais valides. Refaire les deux séries
  avec deux paquets et l’interpréteur à la limite. Réduire les plafonds si
  l’audio perd des blocs, si la mémoire manque ou si l’arrêt prend du retard.
  **Aucun plafond V1 définitif ne peut être déduit de la compilation seule.**
