# K151 · retour au firmware officiel avant le premier essai

**Aucune écriture autorisée par cette fiche.** La sauvegarde a été contrôlée en
lecture seule sur un K151. Le retour physique au firmware officiel reste à qualifier.
Consigner chaque preuve sur le banc. Arrêter au premier écart ou champ inconnu.
Conserver les images, empreintes et identifiants dans un volume privé chiffré hors
du dépôt et des journaux partagés. Une copie contient potentiellement les accès Wi-Fi.

## Résultats du premier contrôle en lecture seule

Les deux images de 16 Mio étaient identiques octet par octet. La relecture
indépendante des 16 Kio de NVS a confirmé les deux zéros enregistrés. Leur
cohérence numérique ne prouve pas le centrage mécanique.

Le chargeur, `ota_0` et le conteneur de ressources correspondaient au paquet
M5Stack 1.6.0. L’image `ota_1` correspondait à la 1.6.2. Les données OTA
désignaient `ota_1`. Confirmer dans le journal de démarrage l’image
effectivement chargée. Réinstaller le paquet 1.6.2 complet changerait aussi
le chargeur et les ressources. Garder la copie intégrale propre au robot.

Le contrôle du port dans M5Burner et le relevé de révision ont été reportés
pour cette seule lecture. Ils restent nécessaires avant toute écriture, avec
la copie sur un second support et les autres contrôles ci-dessous.

## Préparer le retour sans écrire

1. Réserver un K151 de test, son port série et une alimentation stable. Retirer la
   microSD. Noter la révision, le numéro du robot, la version officielle, la position
   de repos et le résultat des autotests écran, micro (son synthétique) et servos.
   Ne jamais forcer la tête. Arrêter si les moteurs frottent ou si l’origine est douteuse.
   Sur macOS, ouvrir Bash dans l’environnement Python d’esptool. Comparer les
   sorties de `python -m serial.tools.list_ports` avant et après le branchement
   USB-C. Repérer le nouveau chemin `/dev/cu.…` et le confirmer dans M5Burner.
   Si plusieurs ports apparaissent, lever l’ambiguïté avant de poursuivre.
2. Suivre la [notice M5Stack](https://docs.m5stack.com/en/StackChan/#restore-factory-firmware).
   Dans M5Burner, rechercher **StackChan**, cocher **Only Official** et télécharger
   l’image adaptée. Consigner version et empreinte. Vérifier sa disponibilité hors
   ligne et la détection du bon port, puis quitter **avant Burn**. Si le système
   refuse l’application, garder ses protections actives et suspendre le flash.
   Privilégier le câble USB-C de données de la base. Pour le mode téléchargement, maintenir
   RST trois secondes et relâcher au voyant vert. Ne pas dissocier le compte.
3. Dans un nouveau répertoire privé vide, avec ESP-IDF **v6.1.1** (`IDF_PATH`)
   et esptool **5**, revérifier le port en mode téléchargement et définir
   `PORT` avec le chemin exact du seul robot réservé.
   Laisser le robot en mode téléchargement entre les lectures. Vérifier son identité,
   [l’état des protections](https://docs.espressif.com/projects/esptool/en/latest/esp32s3/esptool/advanced-commands.html)
   et les 16 Mio annoncés avant de poursuivre. Secure Boot, chiffrement de flash
   ou NVS, téléchargement restreint, lecture impossible ou identité ambiguë
   imposent l’arrêt. Ne modifier aucun eFuse, ne jamais forcer une opération.

```bash
set -euo pipefail
umask 077
robot=(esptool --chip esp32s3 --port "${PORT:?}" --before no-reset --after no-reset --no-stub --connect-attempts 1)
"${robot[@]}" get-security-info > protections.txt 2>&1
```

Inspecter le rapport en privé avant de continuer. Les
[options de connexion](https://docs.espressif.com/projects/esptool/en/latest/esp32s3/esptool/advanced-options.html)
gardent le chargeur ROM actif sans charger de programme en RAM. La lecture
prend plusieurs minutes. Si la synchronisation échoue, arrêter.

```bash
"${robot[@]}" flash-id > flash.txt 2>&1
"${robot[@]}" read-mac > identite.txt 2>&1
```

Vérifier localement les 16 Mio et l’identité du robot réservé. Les sorties
d’esptool peuvent afficher l’adresse MAC même pendant la lecture de la flash.

## Deux copies indépendantes et les deux zéros

[Lire la flash](https://docs.espressif.com/projects/esptool/en/latest/esp32s3/esptool/basic-commands.html#read-flash-contents-read-flash)
deux fois. Aucun redémarrage du firmware entre les lectures. Ne jamais réutiliser
un répertoire de sauvegarde existant.

```bash
"${robot[@]}" read-flash 0 0x1000000 original.bin > lecture-1.txt 2>&1
"${robot[@]}" read-flash 0 0x1000000 second.bin > lecture-2.txt 2>&1
test "$(wc -c < original.bin)" -eq 16777216
cmp original.bin second.bin
dd if=original.bin of=table.bin bs=4096 skip=8 count=1
python "$IDF_PATH/components/partition_table/gen_esp32part.py" table.bin table.csv
cat table.csv
```

Comparer **la table lue** à la [table M5Stack de référence](https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/partitions.csv).
La suite suppose exactement cette disposition, notamment `nvs` à 0x9000 sur
0x4000 octets, `otadata` à 0xd000, deux applications de 0x4f0000 à 0x20000
et 0x510000, `assets` de 4 Mio à 0xa00000, de sous-type `spiffs`, et
`coredump` de 0x10000 à 0xe00000, sans rien après.
Rester en mode téléchargement jusqu’à la fin de la relecture NVS.

```bash
dd if=original.bin of=nvs.bin bs=4096 skip=9 count=4
"${robot[@]}" read-flash 0x9000 0x4000 nvs-readback.bin > lecture-nvs.txt 2>&1
cmp nvs.bin nvs-readback.bin
tool="$IDF_PATH/components/nvs_flash/nvs_partition_tool/nvs_tool.py"
python "$tool" -i -d none nvs.bin > integrite.txt 2>&1
```

Inspecter le rapport d’intégrité en privé. Refuser toute anomalie, y compris
une erreur de CRC, même si le programme renvoie zéro. Sur la première copie,
trois avertissements `Found unused namespace` désignaient des espaces déclarés
sans clé active. Leurs identifiants étaient distincts, leurs CRC valides et
aucun ne concernait `servo`. [ESP-IDF peut créer un espace dès son ouverture](https://github.com/espressif/esp-idf/blob/v6.1.1/components/nvs_flash/src/nvs_storage.cpp#L610-L656).
Vérifier chaque avertissement sur la copie du robot concerné.

```bash
python "$tool" -f json -d minimal nvs.bin | python -c '
import json, sys
values = {}
for item in json.load(sys.stdin):
    key = item["key"]
    if item["namespace"] == "servo" and key in ("zero_pos_1", "zero_pos_2"):
        if key in values or item["encoding"] != "int32_t" or not 0 <= item["data"] <= 1000:
            sys.exit("Calibration ambiguë ou invalide")
        values[key] = item["data"]
if len(values) != 2:
    sys.exit("Calibration incomplète")
print(json.dumps(values, sort_keys=True))
' > servo.json
shasum -a 256 original.bin second.bin table.bin table.csv nvs.bin nvs-readback.bin servo.json > SHA256SUMS
shasum -a 256 -c SHA256SUMS
```

Comparer les deux valeurs signées à celles du robot d’origine.
Les [clés du constructeur](https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/hal/hal_servo.cpp#L331-L353)
sont propres au robot. Une valeur par défaut ne prouve aucune calibration.
Vérifier une deuxième copie sur un autre support privé chiffré avec
`shasum -a 256 -c SHA256SUMS`.

## Identifier les ressources d’usine sur la copie

Le [build M5Stack](https://github.com/m5stack/StackChan/blob/0ba4c6ba3aa3d910c2240466132fadfcd0b8a7f5/firmware/main/CMakeLists.txt)
peut écrire directement `generated_assets.bin` dans cette partition.
Le sous-type seul ne prouve donc pas la présence d’un système de fichiers.
Sur la copie **en lecture seule**, vérifier l’en-tête et la somme du
[conteneur de référence](https://github.com/78/xiaozhi-esp32/blob/v2.5.2/scripts/build_default_assets.py).

```bash
python - <<'PY'
import struct
with open("original.bin", "rb") as image:
    image.seek(0xA00000)
    count, checksum, length = struct.unpack("<III", image.read(12))
    if not 0 < count <= length // 46 or length > 0x400000 - 12:
        raise SystemExit("Format assets à identifier avant tout essai")
    data = image.read(length)
    if len(data) != length or sum(data) & 0xFFFF != checksum:
        raise SystemExit("Image assets incomplète ou corrompue")
    print("used", length + 12, "outside", 0x400000 - length - 12)
PY
```

Consigner les deux nombres. En cas de format différent, arrêter et identifier la
version constructeur. Mayoli ne lit et n’écrit jamais cette partition.

## Vérifier la zone de stockage de Mayoli

Mayoli enregistre ses réglages et ses jeux de `0xE10000` à la fin de la flash, hors de toute
partition. Le premier démarrage formate cette zone seulement si elle est vierge.

```bash
tail -c +$((0xE10000 + 1)) original.bin | LC_ALL=C tr -d '\377' | wc -c
```

Le résultat doit être `0`. Sinon, la zone contient des données inconnues. Arrêter et les identifier.
Après une coupure pendant le premier formatage, Mayoli refuse aussi de démarrer. Le
seul remède est alors `"${robot[@]}" erase-region 0xE10000 0x1F0000`, avec une autorisation et
seulement si la copie initiale montre cette zone vierge. Cette commande efface aussi les appareils associés,
le Wi-Fi, les jeux importés et les rappels connus du robot.

Après usage, cette zone contient la clé du robot et le mot de passe du Wi-Fi en clair. La
restauration intégrale l’efface. Le secours de M5Burner peut la laisser en place. Avant de
donner un robot, faire la remise à zéro locale puis la restauration intégrale.

## Décider et contrôler le retour

- Identifier le slot actif par l’adresse chargée dans le journal du démarrage
  officiel. Ne pas supposer `ota_0` actif ni compter sur un rollback automatique.
  Si un démarrage sous surveillance a été nécessaire après la sauvegarde,
  revérifier la flash avant tout essai. Conserver la sauvegarde initiale et
  refaire les lectures dans un nouveau dossier si le contenu a changé.
- Avant d’autoriser le premier essai, faire relire le dossier de preuves et
  répéter le plan de retour hors ligne. Vérifier le bon port, l’accès au
  chargeur ROM, les deux images lisibles, le slot actif, la calibration et
  l’image officielle téléchargée. Si une preuve manque, **aucun flash**.
- Pour un essai autorisé séparément, limiter le plan d’écriture à l’image
  applicative dans le slot actif vérifié. Contrôler `esptool image-info`, taille
  arrondie au secteur comprise, et les adresses. Préserver le chargeur, la
  table, l’autre slot, les données OTA, NVS et les ressources. Aucun effacement
  global ou flash automatique d’un projet ESP-IDF. Mayoli écrit ensuite
  le réglage `mayoli/reduce` en NVS et la zone de stockage ci-dessus. Vérifier les zéros après chaque essai.
- Pour revenir exactement à l’état initial avec autorisation, reprendre le
  même robot en mode téléchargement, recontrôler identité, protections et
  empreintes. Restaurer la copie intégrale `original.bin` du même appareil à
  l’adresse 0 en préservant les paramètres flash. Relire les 16 Mio **avant**
  démarrage et exiger une égalité octet par octet. Arrêter en cas d’écart.
- Le secours constructeur **M5Burner → StackChan → Only Official → Burn →
  port vérifié → Start** remet la version distribuée. Il peut perdre les
  données et la calibration. Refaire les lectures et la comparaison des zéros
  avant de commander les moteurs. Si elles échouent, maintenir les servos
  hors tension et demander la procédure de recalibration à M5Stack.
- Démarrer hors ligne. Contrôler version, écran, alimentation, son, test
  microphone synthétique puis **Servo Test → Move To Home** sous surveillance.
  Couper à la première anomalie. N’attester le retour physique qu’après ces
  contrôles. Publier uniquement les résultats anonymisés.
