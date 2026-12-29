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

## Contrat 1

| Champ dans l’ordre du fichier | Format |
| --- | --- |
| Signature | 64 octets Ed25519 sur tous les octets suivants |
| Format | 8 octets ASCII `MAYOLI01` |
| Clé publique | 32 octets Ed25519 |
| Manifeste | Longueur u32 petit-boutiste, puis JSON UTF-8 |
| Sons | Pour chaque réplique, longueur u32 petit-boutiste, puis échantillons PCM |

Les longueurs comptent les octets du contenu. Le fichier se termine après le dernier son. La version 1 accepte au plus 8 Mio par fichier, 32 Kio de JSON, 192 répliques et 15 secondes par son. La cible fixe ses propres limites dans `Limits`, selon la mémoire et le stockage réellement disponibles.

- Le manifeste déclare `contract` (1), `id` (1 à 64 lettres minuscules ASCII ou chiffres, groupes séparés par un tiret), `version` (u32 positif), `title`, `author`, `changes`, `minimum_age`, `language`, `reading_required`, `hardware` et éventuellement `report_url` en HTTPS. La cible n’ouvre aucun lien.
- `rules` contient les règles destinées à l’hôte. `capabilities` exige `voice_input`, `voice_output` et `listening_indicator` à `required`. Pour `head_motion`, choisissez `required` ou `voice` pour accepter la confirmation parlée. Chaque entrée de `replies` contient un `id` u16 positif unique et un `text`. Les répliques 1 (réveil) et 4 (nouvel essai) sont obligatoires.
- Dans `game.dialogue`, l’hôte identifie un des 1 à 16 `words`. Le cœur commence au tour 0. Chaque élément de `turns` donne la réplique `prompt` et une destination `next` par mot, dans le même ordre. Un indice désigne le prochain tour, `null` termine la partie. Le dialogue contient au plus 64 tours. Un doute fait répéter le tour courant. Aucune transcription ne revient à la cible.
- Dans `game.quiz`, `animals` associe à chaque identifiant du cœur un nom, une réponse et des synonymes. Chaque identifiant doit figurer une seule fois, dans l’ordre de votre choix. `settings` fixe questions, difficulté, essais, indices et points après indice. Pour générer un manifeste neuf à partir du catalogue et des répliques du cœur, lancez `cargo run -p mayoli-modules --example quiz -- target/game.json`. Les extraits fournis ont été synthétisés localement avec eSpeak NG en français. Réutilisez les fichiers extraits pour les répliques inchangées.

## Activation sur la cible

Le stockage fournit au `Slot` un fichier complet immuable ou un tampon dont il cède la propriété. Le slot vérifie le candidat avant de toucher à la partie. Sa limite de stockage inclut le fichier actif et le candidat. La première activation réussie lie la clé à l’identifiant pendant la vie du slot, même après retrait.

Pendant le jeu, si `handle` ou `answer` renvoie `CloseMic`, l’adaptateur termine ou annule toute ouverture en cours pour cette écoute et ferme le micro. Il appelle ensuite `Slot::mic_closed(listen_id)` et exécute les actions renvoyées. Le slot attend cette confirmation avant de signaler la coupure ou de solliciter l’hôte. Une confirmation en retard ou en double reste sans effet.

L’adaptateur exécute chaque action de `install`, `remove` et `stop` de façon synchrone. Il renvoie le résultat réel. Il doit pouvoir fermer deux fois la même écoute sans erreur. Si un arrêt échoue, rappelez `stop` pour reprendre à l’action en échec, y compris après un premier lancement sans jeu actif. Le slot suspend les événements et conserve le dernier état connu jusqu’à la fin de l’arrêt.

L’indicateur micro coupé et la première réplique doivent réussir avant la bascule. L’ancien fichier et son historique de parties restent disponibles en cas d’échec. L’adaptateur gère la persistance sur le support physique.

La preuve `cargo test -p mayoli-modules --test seam1 same_binaries -- --nocapture` charge les deux fichiers externes dans le même moteur avec un hôte simulé. Elle compare les sons et les empreintes des deux exécutables, puis contrôle les huit suites de trois mots de B.
