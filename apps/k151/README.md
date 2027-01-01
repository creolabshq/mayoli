# Firmware StackChan K151

**Avant toute écriture, suivre [la procédure de retour et de sauvegarde](RECOVERY.md).**
Sur un premier K151, les deux lectures de la flash et les deux zéros des servos
ont été vérifiés. Mayoli n’a encore jamais été écrit sur un robot. Les pilotes de la
carte compilent mais n’ont jamais tourné. Les [essais sur carte](#essais-sur-carte-à-effectuer-après-autorisation)
restent tous à faire.

Le firmware fait jouer les jeux signés sur le robot. L’adulte le règle depuis la
[mini-app](../desktop/README.md) ou l’[application mobile](../mobile/README.md). Un
ordinateur ou un téléphone de la maison comprend la voix. Le robot joue les sons, tient
le score, ouvre et ferme le micro, et garde les droits, les jeux et les rappels.

| Partie | Rôle |
| --- | --- |
| `src/body.rs` | Relie [`mayoli_setup::robot::Robot`](../../crates/setup/README.md#robot-side) au corps du robot : écran, son, micro, tête, Wi-Fi et stockage |
| `src/robot.rs` | Ligne de la voix entre le robot et son hôte |
| `src/gestures.rs`, `src/display.rs` | Gestes, signes et pages de l’écran |
| `src/vault.rs` | Fichiers du robot, remplacés d’un seul coup |
| `src/lib.rs`, `src/host.rs`, `src/budget.rs`, `src/servo.rs` | Banc d’essai avec un hôte simulé, budgets de mémoire et limites de la tête |
| `firmware/board/` | Pilotes en C pour ESP-IDF |
| `firmware/src/` | Démarrage, adaptation des pilotes et console USB |

Tout sauf `firmware/` se teste sur un ordinateur. Seul `firmware/` exige Xtensa.

## Gestes et signes

| Geste | Effet |
| --- | --- |
| Toucher la tête moins d’une seconde | Réveille Mayoli ou reprend la partie après une longue coupure |
| Garder la main sur la tête une seconde | Arrête la partie, même sans réseau |
| Garder un doigt sur l’écran deux secondes | Coupe la voix sur tous les trajets, même sans réseau. L’adulte doit la rétablir depuis l’app |
| Toucher la tête et l’écran ensemble moins d’une seconde | Affiche un code d’association, sauf pendant une partie |
| Garder la tête et l’écran dix secondes | Demande la remise à zéro. Pour confirmer, garder encore les deux trois secondes dans les dix secondes |

Le robot montre un de ces signes fixes : **micro barré** (coupé), **yeux et
sourire** (écoute) ou **yeux et deux barres** (pause avec écoute). Les pages avec du
texte gardent le micro barré en haut à droite. Si le robot ne lit plus ses capteurs
pendant une demi-seconde, il arrête la partie.

## Liaison avec les appareils de la maison

Le port 47152 sert les réglages et les fichiers, avec [`mayoli-setup`](../../crates/setup/README.md).
Le port 47151 sert la [voix](../../crates/host/README.md#voice-line-of-the-robot). Les deux
chiffrent et authentifient chaque appareil. Le robot annonce son nom sur le réseau avec mDNS.

- **Association.** Sans Wi-Fi connu, le geste ouvre pendant dix minutes un point d’accès
  WPA2 `Mayoli-xxxx` avec un mot de passe aléatoire de dix chiffres. L’écran les affiche avec
  le code à six chiffres, valable deux minutes et trois essais. Le point d’accès se ferme
  trente secondes après la connexion au Wi-Fi de la maison. Ensuite, le geste affiche
  l’adresse du robot à la place.
- **Trajet de la voix.** L’hôte annonce le réseau de la maison ou Tailscale. Pour le réseau
  de la maison, le robot exige une adresse locale. Il la compare à celle que l’hôte lit sur sa
  propre connexion et envoie chiffrée. Un relais change cette adresse, donc le robot raccroche.
  Une passerelle Tailscale passe donc seulement avec le trajet Tailscale et son accord. Le robot
  ne reconnaît pas un autre VPN qui relierait les deux réseaux sans changer les adresses.
- **Partie.** Le robot accepte un hôte à la fois, ordinateur ou téléphone. Il raccroche à la
  fin de la partie ou après six secondes de silence. Une interruption raccroche aussi, pour que
  l’hôte arrête son calcul. L’hôte rappelle aussitôt. Un tour sans réponse s’arrête après 60
  secondes. Le micro s’ouvre quand le signe d’écoute est affiché en entier. Il se ferme avant
  l’envoi du son.

## Stockage

Le firmware utilise les 2 031 616 octets de `0xE10000` à la fin de la flash, hors de la
table de partitions de M5Stack. Il y monte LittleFS. Si le montage échoue, il formate cette
zone seulement si elle est entièrement vierge. Sinon, il refuse de démarrer et ne la modifie pas.
Il ne touche ni aux ressources du constructeur, ni à la table, ni à l’autre application.

- Les droits, les rappels et le Wi-Fi sont écrits à côté puis renommés. Une coupure de courant
  garde l’ancien fichier. Un nouveau jeu remplace l’ancien après un premier lancement réussi. Une
  coupure avant ce moment efface le nouveau jeu et garde l’ancien.
- Les jeux importés partagent 1 700 000 octets, candidat compris. Le quiz est dans le
  firmware. Sa mise à jour (environ 3 Mo) n’y tient pas et demande un nouveau firmware. Le
  robot retrouve le quiz fourni au redémarrage si un adulte l’a retiré.
- La liste des rappels garde sa révision la plus haute. Si le robot ne peut pas lire ses
  droits ou ses rappels, il ne démarre pas.
- La clé du robot et le mot de passe du Wi-Fi ne sont **pas chiffrés** dans la flash. Une
  personne qui ouvre le robot peut les lire. Gardez toute copie de la flash privée.
- La NVS contient les deux zéros des servos du constructeur, lus sans valeur de secours, et
  le réglage `mayoli/reduce`. Sans zéros valides, Mayoli confirme à la voix au lieu de bouger la tête.

Pendant l’écriture d’un jeu, le robot ne joue pas, garde le micro fermé et ne lit pas les gestes.

## Calculs des jeux

`mayoli_modules::FUEL` vaut zéro tant que la durée n’a pas été mesurée sur un K151. Les jeux
du [contrat 2](../../crates/modules/README.md#calcul-facultatif-contrat-2) sont donc refusés à
l’installation. La touche `w` mesure la valeur à écrire dans cette constante, que la mini-app
utilise aussi.

## Compiler sans robot

Depuis la racine, `cargo test -p mayoli-k151` joue tout le parcours avec le vrai
chiffrement : association, essai de la voix, partie, coupures, installation, calcul et rappel.
Pour le binaire, prévoir Rustup, [espup](https://github.com/esp-rs/espup),
Git, Python 3.12 avec venv, CMake, Ninja, les [prérequis ESP-IDF](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/get-started/linux-macos-setup.html)
et esptool 5 dans le PATH. Utiliser un shell dédié au worktree.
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

Ces tailles viennent de la compilation. Elles ne disent rien de la mémoire ou du temps
sur la carte.

| Élément | Octets |
| --- | ---: |
| Quiz signé embarqué | 2 980 653 |
| **`mayoli.bin`** | **5 037 568** |
| Place dans un slot (`0x4f0000`) | 5 177 344 |
| Reste | 139 776 |

La place manque vite. Garder `opt-level = "z"`, `lto = "fat"` et le quiz dans un `static`.
Un `const` le copierait à chaque emploi.

## Console USB

Le robot écrit son journal sur le port USB Serial/JTAG. Il contient l’état du jeu, jamais de
son, de mot reconnu ou de mot de passe. Les commandes sont des caractères ASCII minuscules.
Aucun essai ne démarre seul.

| Touche | Effet |
| --- | --- |
| `i` | Affiche l’empreinte SHA-256 du firmware, le prochain jeu et son empreinte, l’adresse, la marge de pile et la mémoire |
| `w` | Mesure `FUEL` avec le programme le plus lent connu |
| `s` | Lance le banc immobile avec un hôte simulé |
| `m` | Lance le banc avec les moteurs, après un essai `s` valide |
| `r`, `f` | Réduit ou permet les mouvements de la tête. Redémarrer pour l’appliquer aux jeux |
| `d`, `h`, `c`, `a`, `x` | Pendant le banc seulement : [incidents simulés](#coupures-et-incidents-simulés) |

Chaque ligne d’état commence par le temps en millisecondes depuis le démarrage. À la fin
d’une partie, `play` donne les pertes de son et les minimums de mémoire.

## Essais sur carte à effectuer après autorisation

Faire les étapes dans l’ordre et s’arrêter au premier écart. Seules les étapes 1, 7 et 8 écrivent un
firmware et chacune demande une autorisation. Utiliser une alimentation stable et un son
synthétique à niveau modéré. Retirer la microSD. Ouvrir uniquement le port USB du robot réservé.

### 1. Écrire le firmware

Terminer [RECOVERY.md](RECOVERY.md), avec la zone de stockage vierge et un retour prêt.
Lire le slot actif dans le journal officiel, puis écrire **seulement** ce slot, `0x20000`
ou `0x510000`, avec les variables de la fiche.

```bash
esptool --chip esp32s3 image-info "${IMAGE:?}"
"${robot[@]}" write-flash "${SLOT:?}" "$IMAGE"
"${robot[@]}" verify-flash "$SLOT" "$IMAGE"
```

Redémarrer. Noter la ligne `firmware=` et vérifier `servo_zeros=true`. Un message
`K151 halted` arrête l’essai.

### 2. Qualifier la carte avec le banc

1. Comparer les journaux du FT6336U et du [BSP CoreS3 4.1.0](https://github.com/espressif/esp-bsp/blob/299f29dc50455c5d696f576ff69d82d09c5c0e33/bsp/m5stack_core_s3/src/bsp_display.c#L36-L109)
   à la révision physique. `0x10` correspond à ILI9342C, `0x12` à ILI9342E.
   Interrompre en cas d’erreur, de repli du BSP sur C, d’inversion ou de mauvais
   cadrage. Le BSP pilote les rails AXP2101 et l’expandeur AW9523.
   Le PY32 commande VM_EN, coupé au démarrage.
2. Vérifier `reduced=true`, la valeur par défaut. La NVS `mayoli/reduce` conserve ce choix.
   Les repères restent fixes dans les deux modes. Avant l’envoi de `f`, la tête ne
   bouge dans aucun jeu. `m` doit être refusé. Aucun hôte actuel ne demande de
   mouvement pendant une partie. Seul `m` essaie donc les moteurs.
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
   pendant les consignes puis pendant l’écoute. Vérifier que le banc ne
   reprend pas. Après chaque essai, le vrai robot lit de nouveau les gestes
   et peut répondre à un toucher. Toucher
   **l’écran** sans réseau, pendant l’amorçage du micro puis pendant
   l’écoute. Sur le banc, un simple toucher suffit. Il arrête l’essai, coupe les
   moteurs et le son, puis retire la voix du robot. Une panne de repère
   impose aussi l’arrêt. Si le pilote ne confirme pas la coupure du micro,
   le banc réessaie et n’affiche le micro barré qu’après confirmation.
6. À la distance réelle de jeu, dans plusieurs éclairages, faire identifier
   dans le désordre **micro barré** (coupé), **yeux et sourire** (écoute)
   et **yeux et deux barres** (pause avec écoute). Tester sans son, lecture,
   couleur ou mouvement, avec chaque réglage. Noter distance, angle, contraste
   mesuré (cible ≥ 3:1) et confusions. Refaire le contrôle après redémarrage.

#### Coupures et incidents simulés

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
  l’arrêt du banc et le retrait de la voix. Le vrai robot garde l’alerte : l’app doit
  l’afficher et refuser la voix jusqu’à la vérification de l’adulte. Toute panne
  du repère d’écoute déclenche aussi une alerte. Le banc ne signale jamais
  automatiquement `ProtectionRestored`. Vérifier localement la correction
  avant tout redémarrage et demander un nouvel accord avant un nouvel essai.

### 3. Associer et tester la voix

1. Toucher brièvement la tête et l’écran ensemble. Vérifier à l’œil le code, le nom `Mayoli-xxxx` et
   le mot de passe. Rejoindre ce Wi-Fi avec Rune, associer, puis indiquer le Wi-Fi
   de la maison. Vérifier que Rune retrouve le robot, que le point d’accès disparaît, puis
   que le robot revient seul sur le Wi-Fi après une coupure de courant.
2. Refaire le geste. Vérifier le refus d’un code faux, du code précédent et d’un code de plus de deux
   minutes. Un deuxième appareil attend l’accord du premier.
3. Couper Internet. Choisir cet ordinateur comme hôte, autoriser le réseau de la maison et
   choisir « Tester ». Le micro doit rester barré.
4. Brancher un routeur de sous-réseau Tailscale dans la maison et rétablir Internet. Placer
   l’ordinateur sur un autre réseau. Le trajet de la maison doit échouer. Autoriser
   Tailscale et refaire « Tester ». Éteindre la passerelle et vérifier l’échec.

### 4. Jouer une partie complète

Garder le quiz fourni et ses réglages. Diffuser les réponses avec les voix synthétiques, puis les dire soi-même.

1. Réveiller le robot et répondre « oui ». À la question du chat, dire « un chiot ». Attendre un essai
   de moins et l’indice.
2. Dire un mot incertain, puis « raconte-moi une histoire ». Aucun essai ne doit partir.
3. Dire « un chaton ». Attendre 1 point. Finir les cinq questions, puis refuser de rejouer.
4. Pour chaque réponse, noter séparément les paroles diffusées, la transcription, le verdict et l’effet.
   Le journal du robot donne l’effet. Mayoli n’affiche jamais la transcription ni le verdict. Pour
   cet essai seulement, compiler sur l’ordinateur une version locale qui les affiche, sans voix
   d’enfant, puis la supprimer.
5. Écouter le son en entier. `rx_lost` et `tx_lost` doivent rester à zéro.

### 5. Vérifier les protections

Filmer ensemble l’ordinateur et le journal pour mesurer les délais. Le robot constate une
fermeture tout de suite et un silence après six secondes au plus.

1. Couper le réseau de l’hôte pendant la réponse « un chaton », avant le point. Le rétablir pour que
   `connected` revienne 59 s après la ligne `connected: None`. La question doit revenir
   seule. Recommencer avec 60 s. Le robot doit attendre le geste de tête.
2. Refaire les deux essais juste après le point. Le score doit rester à 1.
3. Refaire ces quatre essais avec Tailscale. Noter le délai entre la coupure et la ligne
   `connected: None` pour chaque trajet.
4. Dire « pause ». Dire « reprends » à 29 s et vérifier la reprise. Recommencer sans parler et
   vérifier le micro coupé à 30 s. Recommencer en changeant un réglage dans l’app à 30 s. L’écriture
   en flash retarde la coupure : noter ce retard.
5. Couper le Wi-Fi. Garder la main sur la tête une seconde pendant une question, puis une écoute.
6. Couper le Wi-Fi. Garder un doigt sur l’écran deux secondes pendant une écoute. Redémarrer et
   vérifier que la voix reste retirée jusqu’à un nouvel accord dans l’app.
7. Garder la tête et l’écran dix secondes, puis relâcher et attendre. Rien ne doit changer. Recommencer
   et confirmer. L’ancien appareil et l’ancien hôte doivent être refusés, et le Wi-Fi oublié.

### 6. Remplacer un jeu sans changer le firmware

1. Envoyer `i` et garder les deux empreintes. Importer `crates/modules/tests/echo/a.mayoli` avec
   Rune et y jouer.
2. Lancer l’installation de `b.mayoli` et couper le Wi-Fi pendant le transfert. Recommencer et couper
   le courant pendant l’écriture. À chaque fois, A doit encore se lancer.
3. Extraire le quiz avec [`mayoli-module`](../../crates/modules/README.md#importer-et-examiner), changer
   son `id`, le signer avec une clé de test et l’importer. Il doit être refusé pour sa taille ou faute de place.
4. Installer B, y jouer et envoyer `i`. L’empreinte `firmware=` doit être identique à celle du début,
   celle du jeu doit avoir changé. Redémarrer et vérifier que B reste actif.

### 7. Mesurer les calculs

1. Envoyer `w` trois fois au repos, puis trois fois pendant une réplique avec le Wi-Fi actif. Garder la
   plus petite valeur. Si une mesure renvoie `Err(Compute)`, le calibrage a échoué. Garder alors
   `FUEL` à zéro et publier le résultat.
2. Sinon, écrire la valeur dans `FUEL` de `crates/modules/src/compute.rs`. Lancer les tests du dépôt et le
   [contrôle 32 bits](../../AGENTS.md#32-bit-check). Reconstruire le firmware et Rune avec la même valeur.
3. Après une nouvelle autorisation, écrire ce firmware. Signer A avec
   [tour.wat](../../crates/modules/examples/tour.wat) compilé par `wat2wasm`, un nouvel `id` et le contrat 2. Y jouer et garder les lignes
   `play` et `provisional`. Vérifier les [plafonds](#plafonds-initiaux-à-confronter-aux-mesures).

### 8. Rappeler un jeu hors ligne

Personne n’a gardé la graine de la clé de rappel de développement. Pour cet essai, créer une
clé locale qui ne quitte pas l’ordinateur et **ne jamais la publier**. `$ESSAI` est un dossier vide,
sur un volume privé chiffré et hors du dépôt. Même si l’essai s’arrête avant la fin, faire l’étape 7.

```bash
set -e
cargo build -p mayoli-modules
outil="$PWD/target/debug/mayoli-module" avis="$PWD/apps/desktop/assets/recalls"
openssl rand 32 > "$ESSAI/graine"
"$outil" unpack crates/modules/tests/echo/a.mayoli "$ESSAI/jeu"
"$outil" pack "$ESSAI/jeu" "$ESSAI/jeu.mayoli" < "$ESSAI/graine"
tail -c +73 "$ESSAI/jeu.mayoli" | head -c 32 > "$avis/key"
echo '{ "revision": 1, "recalls": [], "incompatibilities": [] }' > "$ESSAI/1.json"
"$outil" notices "$ESSAI/1.json" "$ESSAI/1.list" < "$ESSAI/graine"
cp "$ESSAI/1.list" "$avis/list"
```

Le robot et Rune refusent de démarrer si la liste enregistrée vient d’une autre clé. Il faut donc
changer leur stockage en même temps que la clé. Sur chaque ordinateur, fermer Rune et déplacer
`games/recalls` du dossier de l’app vers un dossier privé. Mettre le robot en mode téléchargement,
copier la zone de Mayoli, puis l’effacer après autorisation. La copie contient la clé du robot et le
mot de passe du Wi-Fi. Ne pas redémarrer avant d’avoir écrit le firmware de l’étape 1.

```bash
"${robot[@]}" read-flash 0xE10000 0x1F0000 "$ESSAI/zone.bin" &&
  test "$(wc -c < "$ESSAI/zone.bin")" -eq $((0x1F0000)) &&
  "${robot[@]}" verify-flash 0xE10000 "$ESSAI/zone.bin" &&
  "${robot[@]}" erase-region 0xE10000 0x1F0000
```

1. Compiler Rune et le firmware avec ces deux fichiers. Après autorisation, écrire ce firmware et
   redémarrer. Associer deux ordinateurs, choisir le premier comme hôte et installer B.
2. Signer une liste de révision 2 qui [rappelle l’empreinte de B](../../crates/modules/README.md#rappels-et-incompatibilités).
   La copier de même dans `list`, puis compiler une deuxième version de Rune pour le second ordinateur.
3. Couper Internet pour toute la maison. Isoler le second ordinateur et y ouvrir sa version. Le rappel
   doit y être « en attente ». Jouer à B avec le premier. La partie doit encore se lancer.
4. Relier le second ordinateur au réseau local pendant la partie. Le jeu doit s’arrêter aussitôt, micro
   coupé, et le second ordinateur doit afficher la confirmation.
5. Redémarrer le robot sans réseau. B doit rester bloqué. Rétablir le réseau local et jouer au quiz.
6. Rouvrir Rune sur le premier ordinateur, qui envoie la révision 1. B doit rester bloqué.
7. Remettre les fichiers avec `git checkout apps/desktop/assets/recalls`. En mode téléchargement et après
   autorisation, réécrire le firmware normal, puis la zone avec
   `"${robot[@]}" write-flash 0xE10000 "$ESSAI/zone.bin"`. Redémarrer seulement ensuite. Sur chaque
   ordinateur, fermer Rune et remettre le `games/recalls` d’origine. Vérifier que tout démarre,
   puis supprimer `$ESSAI`.

### 9. Première partie d’un enfant

Commencer seulement quand toutes les étapes précédentes passent, avec l’accord du parent et un
adulte à côté du bouton d’alimentation. Ne rien enregistrer.

Un enfant de 5 ans qui découvre le jeu réveille le robot, joue les cinq questions sans aide, puis
accepte ou refuse de rejouer. Noter seulement si chaque étape réussit et si Mayoli a compris
au moins une réponse libre en français.

## Relevés à publier

Conserver la révision de carte, le commit, la source d’alimentation et le mode.
Répéter les essais sur batterie. Publier les pires valeurs en octets, sans
identifiant de carte, audio, SSID ou image mémoire.

| Relevé sur K151 | `s` immobile | `m` avec servos | Partie réelle |
| --- | --- | --- | --- |
| Interne 8 bits, minimum libre / plus grand bloc | non mesuré | non mesuré | non mesuré |
| Interne DMA, minimum libre / plus grand bloc | non mesuré | non mesuré | non mesuré |
| PSRAM 8 bits, minimum libre / plus grand bloc | non mesuré | non mesuré | non mesuré |
| Pertes RX / TX | non mesuré | non mesuré | non mesuré |
| Marge de pile (pendant une partie, avec `i`) | non mesuré | non mesuré | non mesuré |
| Trames reçues, crête, scans Wi-Fi | non mesuré | non mesuré | sans objet |
| Échantillons pendant un mouvement avec lecture audio (`overlap`) | sans objet | non mesuré | sans objet |
| Délai de détection d’une coupure, réseau de la maison / Tailscale | sans objet | sans objet | non mesuré |
| `FUEL`, au repos / pendant une réplique | sans objet | sans objet | non mesuré |

- Le banc ouvre une [fenêtre de mesure du tas](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32s3/api-reference/system/heap_debug.html)
  par essai. `min_free` vient du minimum ESP-IDF par capacité. `largest` est
  le minimum des plus grands blocs contigus échantillonnés à chaque tour du banc
  ou à chaque changement d’état d’une partie.
  Ne pas additionner ces mémoires qui se recouvrent. Sur le banc, `stack` indique la marge
  minimale de la tâche principale depuis son démarrage. Avec `i`, c’est celle de la tâche du robot.
- `overlap` compte les relevés pendant les déplacements commandés, avec
  lecture PCM en cours. L’essai moteur exige un compteur positif et le
  retour confirmé des deux axes. Vérifier le mouvement et le son ensemble.
  Le repère reste fixe sur l’écran allumé. Ce relevé ne qualifie ni un
  rafraîchissement SPI pendant le mouvement ni une capture en mouvement.
- L’écran utilise une bande DMA de 20 lignes. Pendant le banc, le robot quitte le Wi-Fi de
  la maison et effectue des balayages passifs en boucle. `scans` compte les succès depuis le
  réveil par geste. Un échec de relance invalide la série.
- Le bus I²S utilise six blocs stéréo de 10 ms par sens. TX fournit l’horloge
  par du silence pendant RX. Le micro ES7210 est coupé pendant la lecture
  sur AW88298. `frames` et `peak` indiquent le nombre de trames et la crête
  absolue en unités PCM. Les tampons de capture sont effacés. `rx_lost` et
  `tx_lost` comptent les débordements de file et transferts courts ou en erreur.
  Ils ne détectent pas tous les défauts acoustiques. Vérifier aussi à l’oreille.
  L’essai exige une pause terminée, un scan réussi, un signal non nul et zéro perte.

## Plafonds initiaux à confronter aux mesures

- Pour [#52](https://github.com/creolabshq/mayoli/issues/52), essayer **64 Kio**
  de mémoire linéaire, **5 ms** par appel et **1 Kio** de sortie uniquement
  s’il reste 32 Kio internes, un bloc DMA de 8 Kio, 512 Kio libres en PSRAM
  et un bloc PSRAM de 256 Kio. Sinon le banc propose zéro pour Wasm.
  `w` compte la création de la page mémoire, que `fuel` ne limite pas. Garder `FUEL`
  à zéro quand le banc propose zéro. Mesurer aussi la pile et le coût de
  l’interpréteur. Sur un Linux 32 bits, le pire programme de 8 Kio essayé
  demande 420 Kio à la vérification et en garde 350 tant que le jeu est chargé.
  Une mise à jour cumule le jeu actif et le candidat. Les 512 Kio ci-dessus
  ne suffisent donc pas dans le pire cas.
- Retenir le plus petit budget des essais valides. Refaire les deux séries
  avec deux paquets et l’interpréteur à la limite. Réduire les plafonds si
  l’audio perd des blocs, si la mémoire manque ou si l’arrêt prend du retard.
  **Aucun plafond V1 définitif ne peut être déduit de la compilation seule.**
