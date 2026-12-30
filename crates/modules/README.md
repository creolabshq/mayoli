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

Chaque tour doit tenir dans **15 000 octets UTF-8** pour les règles et les données transmises au juge. Le calcul inclut les consignes intégrées, les exemples après substitution, les synonymes et, dans un dialogue, le texte de la réplique et les choix de mots. L’outil et la cible vérifient tous les tours. Un seul dépassement suffit à refuser le fichier avant l’arrêt du jeu actif. Vérifiez aussi le jeu avec le modèle prévu, dont la limite de contexte se mesure en jetons.

- Le manifeste déclare `contract` (1), `id` (1 à 64 lettres minuscules ASCII ou chiffres, groupes séparés par un tiret), `version` (u32 positif), `title`, `author`, `changes`, `minimum_age`, `language`, `reading_required`, `hardware` et éventuellement `report_url` en HTTPS. La cible n’ouvre aucun lien.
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

## Activation sur la cible

Le stockage fournit au `Slot` un fichier complet immuable ou un tampon dont il cède la propriété. Le slot vérifie le candidat avant de toucher à la partie. Sa limite de stockage inclut le fichier actif et le candidat. La première activation réussie lie la clé à l’identifiant pendant la vie du slot, même après retrait.

Dès le démarrage, transmettez à `Slot::handle` les événements du cœur, y compris `TimeAdvanced` avant chaque entrée et les événements d’accès. Sur ordinateur, signalez la visibilité réelle de la fenêtre avec `GameVisibility`. Le lancement exige une fenêtre visible et un écran déverrouillé. L’installation et le retrait exigent un appareil de configuration appairé et une nouvelle authentification (`Reauthenticated`).

L’hôte vocal a besoin d’un accord pour le trajet choisi. Signalez sa présence par `HostReady` et toute coupure par `LinkLost`. Vérifiez que les deux appareils ont sélectionné la même empreinte de fichier. Sur l’[hôte local](../host/README.md), utilisez `Module::from_package` avec le paquet vérifié et le contexte du tour. Remettez le résultat de `TargetLink::result` à `Slot::handle`. Pour un appel direct à `Slot::answer`, transmettez la source authentifiée, l’identifiant d’écoute et la tentative. Le cœur gère le délai de reprise et le geste requis après une interruption.

Quand `handle` ou `answer` renvoie `CloseMic`, terminez ou annulez toute ouverture en cours pour cette écoute et fermez le micro. Une fois le micro fermé, appelez `Slot::mic_closed(listen_id)` et exécutez les actions renvoyées. Le slot attend cette confirmation avant d’afficher le repère « micro coupé » ou de solliciter l’hôte. Une confirmation en retard ou en double reste sans effet.

Pendant la fermeture, continuez à transmettre les changements de droits, de liaison et de visibilité. Exécutez immédiatement `StopSending`, `ClearExchange` et `AlertAdult`, même si la fermeture échoue. Après un incident critique, vérifiez les corrections localement avant de signaler `ProtectionRestored`. Un nouvel accord est requis pour la voix.

Exécutez chaque action de `install`, `remove` et `stop` de façon synchrone et renvoyez son résultat réel. Fermer deux fois la même écoute doit être sans effet indésirable. Si un arrêt échoue, rappelez `stop` pour terminer les actions en attente, y compris après un premier lancement sans jeu actif.

Le repère « micro coupé » et la première réplique doivent réussir avant la bascule. Un échec de lecture conserve l’ancien fichier et son historique. Un défaut du repère déclenche un incident critique. L’adaptateur gère la persistance sur le support physique.

La preuve `cargo test -p mayoli-modules --test seam1 same_binaries -- --nocapture` charge les deux fichiers externes dans le même moteur avec un hôte simulé. Elle compare les sons et les empreintes des deux exécutables, puis contrôle les huit suites de trois mots de B.
