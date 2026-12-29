# Comprendre une réponse libre d’enfant en français, hors ligne

Étude pour [Comment écouter et comprendre une réponse libre d’enfant en français sans service distant ?](https://github.com/creolabshq/mayoli/issues/35)

Carte de référence — [Mayoli V1 — Cadrer le premier jeu vocal sur StackChan et les applications](https://github.com/creolabshq/mayoli/issues/32)

Étude documentaire du 29 décembre 2026. Aucun enregistrement, appel d’inférence ou essai matériel.

**Proposition pour le premier essai** — Relier le K151 à un ordinateur sur le réseau local. Le robot parle et écoute. L’ordinateur détecte la parole et transcrit avec Whisper `small`. Le jeu interprète la réponse. Sur téléphone, commencer par `base`. En cas de doute, Mayoli demande une précision et laisse le score intact.

## Un tour de jeu à tester

1. **Parler.** Le [K151](https://docs.m5stack.com/en/StackChan) joue sur son haut-parleur les questions, indices et relances fournis en français avec le jeu. Signaler l’ouverture du micro après le dernier son pour limiter l’écho. Une réponse anticipée risque d’être coupée.
2. **Écouter.** Régler le gain d’un des deux micros du K151. Envoyer du [PCM mono 16 bits à 16 kHz](https://docs.m5stack.com/en/homeassistant/devices/stackchan) à l’hôte appairé sur une liaison chiffrée (32 ko/s). Limiter l’écoute à la fenêtre de réponse, avec un délai maximal à calibrer.
3. **Détecter.** Essayer [Silero VAD 6.2.0](https://huggingface.co/ggml-org/whisper-vad/blob/main/ggml-silero-v6.2.0.bin) (885 ko, MIT) [en continu dans whisper.cpp](https://github.com/ggml-org/whisper.cpp/blob/master/include/whisper.h#L644-L656). Garder les 250 ms précédant la détection (8 ko) pour préserver le premier mot. Comparer 400 et 800 ms de silence final sur « euh… le chat ».
4. **Transcrire.** Configurer Whisper [multilingue](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md) en français (`fr`), sans traduction. Transmettre au moteur de jeu un résultat final lié au tour en cours, avec les éventuels défauts de capture. Le module interprète la réponse une seule fois. La répartition du jeu entre le K151 et l’hôte reste à décider.

L’hôte peut être un ordinateur (macOS, Linux, Windows) ou un téléphone (iOS, Android, application au premier plan). Pour la mini-app desktop sans robot, essayer [CPAL](https://github.com/RustAudio/cpal) pour accéder au micro et au haut-parleur. Sur le Web, tester [getUserMedia en contexte sécurisé avec autorisation](https://www.w3.org/TR/mediacapture-streams/#dom-mediadevices-getusermedia) et [whisper.cpp en WebAssembly](https://github.com/ggml-org/whisper.cpp/tree/master/examples/whisper.wasm).

**Sans Internet**, préinstaller ou importer moteurs, modèles et sons. Vérifier leur présence avant d’écouter. Écarter la dictée par défaut, qui [peut transmettre l’audio](https://developer.android.com/reference/android/speech/SpeechRecognizer). Si l’hôte devient indisponible, arrêter l’écoute, suspendre le tour et ignorer les résultats tardifs. Vérifier cette configuration sur le seul réseau local. Pour le cas Tailscale, voir [Quand un ordinateur ou un téléphone peut-il héberger un service pour le robot sur le réseau local ou via Tailscale ?](https://github.com/creolabshq/mayoli/issues/36)

## Ce que permettent les moteurs

Les 16 Mo de flash et 8 Mo de PSRAM du [K151](https://docs.m5stack.com/en/StackChan) ne suffisent à aucun des transcripteurs comparés. [WakeNet et MultiNet](https://github.com/espressif/esp-sr) se limitent respectivement aux mots de réveil (dont le français avec WakeNet10) et aux commandes en chinois ou en anglais.

| Moteur et modèle | Taille du modèle | Mémoire indicative |
|---|---:|---:|
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp#memory-usage) et [Whisper](https://github.com/openai/whisper#license) `small`, tous deux sous licence MIT | 466 Mio | ≈ 852 Mo |
| Même moteur, Whisper `base` (MIT) | 142 Mio | ≈ 388 Mo |
| [Vosk](https://github.com/alphacep/vosk-api) et [vosk-model-small-fr-0.22](https://alphacephei.com/vosk/models), tous deux Apache-2.0 | ≈ 41 Mo compressés | ≈ 300 Mo pour les petits modèles |

Un [essai de 2022](https://github.com/ggml-org/whisper.cpp/issues/89) donne 220 ms sur MacBook M1 Pro et 1 091 ms sur iPhone 13 mini pour le seul encodeur `base`. Le délai complet et le pic mémoire restent à mesurer. Comparer [Vosk en continu](https://github.com/alphacep/vosk-api/blob/master/src/vosk_api.h#L224-L292) sur ordinateur et Android. La [distribution officielle pour iOS](https://alphacephei.com/vosk/install) se fait sur demande.

Pour réduire l’audio transmis, essayer [VADNet1 medium](https://docs.espressif.com/projects/esp-sr/en/latest/vadnet/README.html) sur le robot. Sur ESP32-S3 à PSRAM octale, Espressif mesure 20,1 ko internes et 299,2 ko de PSRAM à l’initialisation en mono, hors tampon. La [licence ESP-SR](https://github.com/espressif/esp-sr/blob/master/LICENSE) vise les produits Espressif. Vérifier les droits sur les poids et leur taille en flash.

[Piper](https://github.com/OHF-Voice/piper1-gpl) peut synthétiser des phrases variables sur l’hôte. Le moteur est sous [GPL-3.0-or-later](https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/LICENSING.md). Pour [fr_FR-siwis-medium](https://huggingface.co/rhasspy/piper-voices/blob/main/fr/fr_FR/siwis/medium/fr_FR-siwis-medium.onnx) (63,2 Mo), [CC BY 4.0](https://huggingface.co/rhasspy/piper-voices/blob/main/fr/fr_FR/siwis/medium/MODEL_CARD) concerne le corpus. Vérifier séparément les droits sur les poids et la diffusion des sons.

## Ce qu’on sait des voix d’enfants

- **Jeu en français.** Sur 2 040 parties à domicile parmi les plus bruyantes, [Mallow](https://engineering.mallow.fr/blog/posts/beta-speech-dataset/) rapporte 25 à 29 % d’erreurs de mots chez les enfants, contre 15 à 18 % chez les adultes pour ses meilleurs systèmes. Dans [son essai de Silero](https://engineering.mallow.fr/blog/posts/addressee-aware-vad/), la détection retrouve 64 % des réponses des enfants et 81 % de celles des adultes. Ces chiffres portent sur la parole adressée à leur jeu. Ils ne mesurent ni l’exactitude du verdict ni les performances du K151.
- **Comparaison indirecte.** Sur [12 enfants de 7 à 8 ans jouant en anglais](https://aclanthology.org/2023.bea-1.56.pdf#page=8), après nettoyage, Whisper `small` obtient 40,5 % d’erreurs de mots contre 50 % pour `base`. Sur le corpus de [français lu FLEURS](https://arxiv.org/pdf/2205.12446#page=2), le [tableau 13 de Whisper](https://cdn.openai.com/papers/whisper.pdf#page=24) donne 15 % contre 28,5 %. Ces résultats motivent l’essai de `small` sans prédire les décisions du jeu ni départager Whisper et Vosk sur Mayoli.

## Quand faire répéter

Pour « Quel animal miaule ? », le module peut associer plusieurs expressions à un même animal. Vérifier les mots entiers, les négations et les corrections avant de proposer un verdict. « Je pense que c’est le petit chat de mamie » peut ainsi désigner le chat sans exiger une phrase type. Ce procédé ne couvre pas toutes les paraphrases. En cas d’ambiguïté, demander une précision. [Whisper peut inventer du texte](https://github.com/openai/whisper/blob/main/model-card.md). Si la transcription perd « pas », le jeu ne peut plus distinguer « pas le chat » de « le chat ».

| Ce que reçoit le jeu | Réaction proposée |
|---|---|
| « Le petit chat de mamie », « un minou » | Accepter si le jeu admet ces formulations. |
| « Pas le chat », « chat ou chien », « le chien… non, le chat » | Demander « Tu choisis quel animal ? » |
| « Chatière », phrase coupée, voix mêlées, doute sur un mot | Faire répéter sans noter. |
| Silence, bruit seul, écho, transcription vide | Relancer. Après deux essais sans réponse claire, proposer un indice ou le passage à la question suivante. |
| « Un chien » clairement affirmé | Compter une erreur si le jeu le prévoit. Au moindre doute, faire confirmer. |

Les réactions ci-dessus sont des exemples à discuter dans [Comment Mayoli juge-t-il une réponse libre sans pénaliser une erreur d’écoute ?](https://github.com/creolabshq/mayoli/issues/39)

## Vérifier sans conserver de voix

1. Tester les textes ci-dessus puis les faire synthétiser avec pauses. Ajouter séparément silence, bruit, écho et voix de fond. Sur le K151 réel, varier la distance, les mouvements des servos et le départ anticipé. Régler avec des adultes, puis, avec l’accord de l’adulte responsable et de l’enfant, observer une partie accompagnée que l’enfant peut interrompre.
2. Pour une même fenêtre de réponse, comparer en mémoire la transcription complète à celle des seuls segments détectés par Silero. Inclure « non », « oui », « pas le chat » et le silence. Compter séparément les débuts de phrase perdus et les mots inventés pendant le silence. Appliquer le même modèle et les mêmes règles aux deux versions.
3. Un observateur indique le sens en direct. Par condition, rapporter au nombre de tours les réponses manquées, validations à tort, pénalités injustes, relances et décisions correctes au premier essai. Exiger un score inchangé sur les silences, échos et coupures contrôlés.
4. Mesurer par appareil et modèle, à froid puis à chaud, la médiane et le 95e centile du délai entre dernier mot et premier son, attente de silence comprise. Utiliser la fin connue des phrases synthétiques. Relever le pic mémoire du processus et des accélérateurs, ainsi que les [minima libres en RAM interne et PSRAM](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/system/heap_debug.html).
5. Redémarrer sans Internet puis couper le réseau local en pleine réponse. Vérifier l’absence de trafic externe. Garder l’audio et le texte en mémoire volatile, hors des fichiers, journaux et rapports d’erreur. Purger les tampons à la fin ou à l’abandon du tour. Ne garder que des totaux par condition, sans identifiant individuel.
