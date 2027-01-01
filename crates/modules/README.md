# Créer et vérifier un jeu signé

Depuis la racine du dépôt, compilez une fois l’outil avec `cargo build -p mayoli-modules`. Les commandes suivantes utilisent l’exécutable local. Elles fonctionnent hors ligne.

## Importer et examiner

```sh
target/debug/mayoli-module verify modules/bebes-animaux/quiz.mayoli
target/debug/mayoli-module unpack modules/bebes-animaux/quiz.mayoli target/quiz-source
```

`verify` indique la version, l’auteur déclaré, sa clé publique et l’empreinte SHA-256 du fichier entier. Comparez la clé à une référence de confiance. Un tiers peut choisir le même nom affiché. La signature ne vaut pas approbation du contenu par Mayoli.

`unpack` vérifie le fichier avant de créer un répertoire contenant `game.json` et un fichier audio `<id>.pcm` par réplique. Choisissez un dossier de sortie neuf. Les noms de fichiers proviennent uniquement des identifiants numériques.

## Signer avec votre clé

Pour partir d’un petit dialogue, extrayez [A](tests/echo/a.mayoli) ou [B](tests/echo/b.mayoli). Ces fichiers de test sont réservés à l’import direct.

```sh
target/debug/mayoli-module unpack crates/modules/tests/echo/a.mayoli target/mon-jeu
```

Modifiez l’identifiant, l’auteur, la fiche, les règles et les tours dans `target/mon-jeu/game.json`. Conservez les sons dont vous avez besoin et préparez les nouvelles répliques en PCM mono 8 kHz, 8 bits non signés, sans en-tête. L’outil suit l’ordre de `replies`.

Pour un nouvel auteur, générez une seule fois une graine Ed25519 de 32 octets aléatoires avec le générateur du système. Conservez-la dans un coffre hors du dépôt. Fournissez ces 32 octets bruts sur l’entrée standard de `pack`. Exemple en shell POSIX avec une clé déjà protégée par les droits du compte.

```sh
target/debug/mayoli-module pack target/mon-jeu target/mon-jeu.mayoli < "$HOME/.keys/mon-jeu.seed"
target/debug/mayoli-module verify target/mon-jeu.mayoli
```

`pack` et `unpack` préparent la sortie dans un dossier temporaire à côté de la destination. Ils publient le résultat une fois toutes les écritures terminées, sans remplacer un fichier ou un dossier existant. Après une erreur d’écriture, relancez la commande avec le même chemin.

Pour une mise à jour, gardez l’identifiant et la clé et augmentez la version entière. Ne transmettez que le fichier signé.

## Contrats 1 et 2

Le contrat 2 ajoute un [calcul WebAssembly](#calcul-facultatif-contrat-2). Sans calcul, gardez le contrat 1.

| Champ dans l’ordre du fichier | Format |
| --- | --- |
| Signature | 64 octets Ed25519 sur tous les octets suivants |
| Format | 8 octets ASCII `MAYOLI01` |
| Clé publique | 32 octets Ed25519 |
| Manifeste | Longueur u32 petit-boutiste, puis JSON UTF-8 |
| Calcul (contrat 2) | Longueur u32 petit-boutiste, puis programme WebAssembly |
| Sons | Pour chaque réplique, longueur u32 petit-boutiste, puis échantillons PCM |

Les longueurs comptent les octets du contenu. Le fichier se termine après le dernier son. Un fichier contient au plus 8 Mio, 32 Kio de JSON, 8 Kio de calcul, 192 répliques et 15 secondes par son. La cible fixe ses propres limites dans `Limits`, selon la mémoire et le stockage réellement disponibles.

Chaque tour doit tenir dans **15 000 octets UTF-8** pour les règles et les données transmises au juge. Le calcul inclut les consignes intégrées, les exemples après substitution, les synonymes et, dans un dialogue, le texte de la réplique et les choix de mots. Le contrat 2 y réserve la plus longue sortie du calcul. L’outil et la cible vérifient tous les tours. Un seul dépassement suffit à refuser le fichier avant l’arrêt du jeu actif. Vérifiez aussi le jeu avec le modèle prévu, dont la limite de contexte se mesure en jetons.

- Le manifeste déclare `contract` (1 ou 2), `id` (1 à 64 lettres minuscules ASCII ou chiffres, groupes séparés par un tiret), `version` (u32 positif), `title`, `author`, `changes`, `minimum_age`, `language`, `reading_required`, `hardware` et éventuellement `report_url` en HTTPS. La cible n’ouvre aucun lien.
- `rules` contient les règles destinées à l’hôte. `capabilities` exige `voice_input`, `voice_output` et `listening_indicator` à `required`. Pour `head_motion`, choisissez `required` ou `voice` pour accepter la confirmation parlée. Chaque entrée de `replies` contient un `id` u16 positif unique et un `text`.
- Dans `game.dialogue`, l’hôte identifie un des 1 à 16 `words`. Le cœur commence au tour 0. Chaque élément de `turns` donne la réplique `prompt` et une destination `next` par mot, dans le même ordre. Un indice désigne le prochain tour, `null` termine la partie. Le dialogue contient au plus 64 tours. Un doute fait répéter le tour courant. Aucune transcription ne revient à la cible.
- Dans `game.quiz`, `animals` associe à chaque identifiant du cœur un nom, une réponse et des synonymes. Chaque identifiant doit figurer une seule fois, dans l’ordre de votre choix. `settings` fixe questions, difficulté, essais, indices et points après indice. Pour générer un manifeste neuf à partir du catalogue et des répliques du cœur, lancez `cargo run -p mayoli-modules --example quiz -- target/game.json`. Les extraits fournis ont été synthétisés localement avec eSpeak NG en français. Réutilisez les fichiers extraits pour les répliques inchangées.

### Annonces obligatoires

Les deux types de jeux fournissent les annonces suivantes. Dans un dialogue, réservez ces dix identifiants aux annonces du cœur. Choisissez d’autres identifiants pour les répliques `prompt`. Les fichiers A et B utilisent 30 à 34.

| Annonce | Robot | Ordinateur |
| --- | --- | --- |
| Invitation à jouer | 1 | 21 |
| Nouvel essai après un échec | 4 | 24 |
| Reprise automatique | 6 | 6 |
| Hôte indisponible au réveil | 15 | 15 |
| Liaison interrompue | 16 | 26 |
| Geste requis pour reprendre | 17 | 27 |

Pour le quiz, le générateur inclut aussi les consignes de pause des deux appareils et toutes les réponses du catalogue. `Package::playback` choisit la variante selon `Gesture::Head` ou `Gesture::Character`.

## Calcul facultatif (contrat 2)

Un calcul fournit une donnée à l’IA à chaque tour, par exemple un numéro ou une difficulté. Il ne rend aucun verdict, ne déclenche aucune action et n’accède ni aux pilotes, ni au réseau, ni au stockage. Placez le programme dans `compute.wasm` à côté de `game.json`, déclarez `"contract": 2` puis lancez `pack`. [tour.wat](examples/tour.wat) montre un programme complet.

Le programme exporte :

- `memory`, une mémoire d’une page de 64 Kio au plus.
- `compute`, une fonction qui reçoit neuf `i32` dans cet ordre : tour de dialogue, question, position de la question, nombre de questions, essais utilisés, essais restants, indices utilisés, indices restants et score. Une valeur absente vaut 0. Elle renvoie un `i64`. Ses 32 bits de poids fort donnent l’adresse du texte dans `memory`, les 32 autres sa longueur en octets.

Le texte contient 1 à 1 024 octets UTF-8, sans caractère de contrôle et pas seulement des espaces. La cible refuse à l’installation tout import, plus de 16 exports, les fonctions à plusieurs résultats, les nombres à virgule flottante, les constantes étendues, la mémoire 64 bits et les données placées hors de la page. En Rust, compilez pour `wasm32-unknown-unknown` avec `-C link-arg=-zstack-size=8192`, car la pile par défaut dépasse une page.

Chaque appel part d’une mémoire neuve. La cible limite sa durée avec un nombre d’instructions, `Limits::fuel`. Le robot et la mini-app utilisent la même constante `FUEL`. Elle vaut zéro, ce qui refuse le contrat 2, jusqu’à la [mesure sur un K151](../../apps/k151/README.md#7-mesurer-les-calculs). `calibrate` fait cette mesure avec `src/slowest.wasm`, qui parcourt les instructions les plus lentes. Après un dépassement ou une erreur, ou si le texte dépasse la place restante du modèle, la partie continue et l’IA reçoit la mention « indisponibles ». Écrivez des règles qui restent jouables dans ce cas.

## Rappels et incompatibilités

Mayoli signe une liste unique et cumulative. Les cibles la vérifient hors ligne, quel que soit l’appareil qui la relaie.

| Situation | Effet sur la cible |
| --- | --- |
| Rappel pour un danger confirmé | Arrête la partie, coupe le micro et bloque ce fichier exact pour toujours |
| Incompatibilité connue | Laisse finir la partie, puis bloque ce fichier sur la cible citée. Un dialogue commence au geste de réveil, un quiz à la réponse « oui ». Le quiz annonce son score sans rouvrir le micro pour une revanche |
| Simple retrait du catalogue | Aucun. N’ajoutez rien à la liste |

Le fichier bloqué reste en place. Les autres versions restent utilisables, même plus anciennes que la version bloquée.

```json
{
  "revision": 2,
  "recalls": [
    { "fingerprint": "<SHA-256 en 64 chiffres hexadécimaux>", "reason": "Une consigne met l’enfant en danger." }
  ],
  "incompatibilities": [
    {
      "fingerprint": "<SHA-256>",
      "target": "k151",
      "reason": "Le son se coupe sur ce robot.",
      "compatible": { "version": 3, "fingerprint": "<SHA-256 de la version vérifiée>" }
    }
  ]
}
```

`target` vaut `k151` ou `desktop`. `compatible` vaut `null` si aucune version n’a été vérifiée. `reason` est montrée à l’adulte. Augmentez `revision` à chaque liste et reprenez tous les rappels précédents. Une cible refuse une liste qui en oublie un. Une incompatibilité corrigée peut disparaître.

```sh
target/debug/mayoli-module notices avis.json avis.bin < "$HOME/.keys/mayoli.seed"
```

Le fichier commence par 64 octets de signature Ed25519 sur tous les octets suivants, puis les 8 octets ASCII `MAYOLIR1` et le JSON jusqu’à la fin. Il contient au plus 64 Kio.

## Activation sur la cible

Une cible qui garde plusieurs jeux utilise un `Shelf`. Il crée un `Slot` par identifiant, vérifie la place totale avant d’installer et transmet l’heure, les droits et la visibilité au jeu choisi. `Shelf::choose` prépare le jeu du prochain réveil et `Shelf::configure` ses réglages, qui remplacent ceux du fichier pour un quiz. Après un redémarrage, rappelez `bind` pour chaque auteur connu, `restore` pour chaque fichier actif, puis `configure` et `choose`. Les règles suivantes valent pour chaque slot.

Le stockage fournit au `Slot` un fichier complet immuable ou un tampon dont il cède la propriété. Le slot vérifie le candidat avant de toucher à la partie. Sa limite de stockage inclut le fichier actif et le candidat. La première activation réussie lie la clé à l’identifiant pendant la vie du slot, même après retrait.

Créez un `Registry` avec la clé publique de Mayoli intégrée au logiciel et la cible, puis donnez-lui la dernière liste enregistrée avec `Registry::apply`. Si cette liste est illisible, ne lancez aucun jeu. Passez une copie de ce registre à chaque slot. Après un redémarrage, `Slot::restore` recharge le fichier actif sans nouvel accord. Un fichier bloqué revient dans le slot mais ne se lance pas.

À la réception d’une liste, suivez cet ordre :

1. `Registry::apply` vérifie la liste et renvoie le registre suivant, sans modifier l’actuel. `Error::Version` signale une liste déjà connue ou plus ancienne.
2. Enregistrez les octets signés par remplacement atomique.
3. Passez le registre suivant à `Slot::enforce` sur chaque slot, même si l’enregistrement a échoué. Il exécute l’arrêt nécessaire comme `stop`.
4. Si tout a réussi, gardez le registre suivant pour les prochains slots et confirmez sa `revision` à l’expéditeur. Sinon, gardez l’actuel, ne créez aucun slot et recommencez avec les mêmes octets. D’ici là, n’acceptez aucune autre liste, sauf une plus récente qui garde tous les rappels de la liste inachevée.

`Slot::block` donne l’explication à afficher et la version compatible éventuelle.

Dès le démarrage, transmettez à `Slot::handle` les événements du cœur, y compris `TimeAdvanced` avant chaque entrée et les événements d’accès. Sur ordinateur, signalez la visibilité réelle de la fenêtre avec `GameVisibility`. Le lancement exige une fenêtre visible et un écran déverrouillé. L’installation et le retrait exigent un appareil de configuration appairé et une nouvelle authentification (`Reauthenticated`).

L’hôte vocal a besoin d’un accord pour le trajet choisi. Signalez sa présence par `HostReady` et toute coupure par `LinkLost`. Vérifiez que les deux appareils ont sélectionné la même empreinte de fichier. Sur l’[hôte local](../host/README.md), utilisez `Module::from_package` avec le paquet vérifié, le contexte du tour et la donnée reçue. La cible obtient cette donnée avec `Slot::compute` et l’envoie par `TargetLink::send`. Remettez le résultat de `TargetLink::result` à `Slot::handle`. Pour un appel direct à `Slot::answer`, transmettez la source authentifiée, l’identifiant d’écoute et la tentative. Le cœur gère le délai de reprise et le geste requis après une interruption.

Quand `handle` ou `answer` renvoie `CloseMic`, terminez ou annulez toute ouverture en cours pour cette écoute et fermez le micro. Une fois le micro fermé, appelez `Slot::mic_closed(listen_id)` et exécutez les actions renvoyées. Le slot attend cette confirmation avant d’afficher le repère « micro coupé » ou de solliciter l’hôte. Une confirmation en retard ou en double reste sans effet.

Pendant la fermeture, continuez à transmettre les changements de droits, de liaison et de visibilité. Exécutez immédiatement `StopSending`, `ClearExchange` et `AlertAdult`, même si la fermeture échoue. Après un incident critique, vérifiez les corrections localement avant de signaler `ProtectionRestored`. Un nouvel accord est requis pour la voix.

Exécutez chaque action de `install`, `remove`, `enforce` et `stop` de façon synchrone et renvoyez son résultat réel. Fermer deux fois la même écoute doit être sans effet indésirable. Si un arrêt échoue, rappelez `stop` pour terminer les actions en attente, y compris après un premier lancement sans jeu actif.

Le repère « micro coupé » et la première réplique doivent réussir avant la bascule. Un échec de lecture conserve l’ancien fichier et son historique. Un défaut du repère déclenche un incident critique. L’adaptateur gère la persistance sur le support physique.

La preuve `cargo test -p mayoli-modules --test seam1 same_binaries -- --nocapture` charge les deux fichiers externes dans le même moteur avec un hôte simulé. Elle compare les sons et les empreintes des deux exécutables, puis contrôle les huit suites de trois mots de B.
