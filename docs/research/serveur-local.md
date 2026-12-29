# Héberger le service vocal du StackChan sur ordinateur ou téléphone

Étude pour [Quand un ordinateur ou un téléphone peut-il héberger un service pour le robot sur le réseau local ou via Tailscale ?](https://github.com/creolabshq/mayoli/issues/36)

Carte de référence — [Mayoli V1 — Cadrer le premier jeu vocal sur StackChan et les applications](https://github.com/creolabshq/mayoli/issues/32)

Étude documentaire du 29 décembre 2026. Aucun essai sur appareil ni réseau réel.

**Un ordinateur éveillé sur le réseau local est le premier hôte à essayer.** Les cinq systèmes permettent à une application ouverte de recevoir une connexion. Sur téléphone, garder l’application visible pendant la partie. Sous Android, tester aussi le verrouillage. Sur les cinq systèmes, la mise en veille peut interrompre la connexion.

Pour une partie sans Internet, installer localement les modèles et les sons à l’avance. L’accès à distance par Tailscale est une option séparée. Si la voix doit rester dans la maison, réserver cet accès aux commandes et garder la reconnaissance sur place.

## Qui ouvre la connexion ?

L’hôte est l’appareil qui exécute la reconnaissance vocale et l’éventuelle IA. Le [K151](https://docs.m5stack.com/en/StackChan/) dispose de microphones et du Wi-Fi 2,4 GHz. Espressif documente les rôles de [client](https://docs.espressif.com/projects/esp-protocols/esp_websocket_client/docs/latest/index.html) et de [serveur WebSocket sécurisé](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/api-reference/protocols/esp_https_server.html).

- **Robot → hôte.** Le robot se connecte au port ouvert par l’application de bureau ou mobile sur l’interface choisie. L’ordinateur peut alors héberger le service sans imposer de serveur au K151.
- **Hôte → robot.** Le K151 écoute. Privilégier ce sens sur mobile et à distance pour éviter un port entrant côté application. Mesurer le coût mémoire sur le robot.

Le rôle de serveur vocal est indépendant du sens de connexion. Sur un [canal bidirectionnel](https://www.rfc-editor.org/rfc/rfc6455.html#section-1.2), le K151 envoie la voix et reçoit le résultat, même si l’hôte a ouvert la connexion. Demander l’accès au micro du téléphone seulement si l’application l’utilise ([iOS](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription), [Android](https://developer.android.com/media/platform/mediarecorder)).

## Disponibilité de l’hôte

Les deux sens exigent un processus actif et un accès réseau autorisé. Verrouiller un ordinateur laisse la session ouverte. La veille peut suivre. La relance automatique est optionnelle.

| Système | Application ouverte | Arrière-plan | Écran verrouillé | Veille | Relance |
| --- | --- | --- | --- | --- | --- |
| macOS | Oui | Oui. [App Nap peut ralentir le processus](https://developer.apple.com/library/archive/documentation/Performance/Conceptual/power_efficiency_guidelines_osx/AppNap.html). | Oui, Mac éveillé. | [Veille forcée](https://developer.apple.com/library/archive/qa/qa1340/_index.html) possible en pleine partie. | [Agent à l’ouverture de session ou démon approuvé au démarrage](https://developer.apple.com/documentation/servicemanagement/smappservice/register%28%29). |
| Linux avec systemd | Oui | Oui | Oui, machine éveillée. | [Processus gelés](https://docs.kernel.org/admin-guide/pm/sleep-states.html) même en veille légère. | [Redémarrage sur échec](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) si configuré. [`linger`](https://www.freedesktop.org/software/systemd/man/latest/loginctl.html) pour un service utilisateur hors session. |
| Windows | Oui | Oui | [Applications ouvertes](https://support.microsoft.com/en-us/accounts-billing/security/user-account-access-in-windows) si le PC reste éveillé. | [Modern Standby](https://learn.microsoft.com/en-us/windows-hardware/design/device-experiences/integrating-apps-with-modern-standby) suspend les applications de bureau et limite les services tiers. | [Service au démarrage](https://learn.microsoft.com/en-us/windows/win32/services/services) même sans session, [reprise sur échec](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/ns-winsvc-sc_action) configurable. |
| iOS | Oui avec [NWListener](https://developer.apple.com/documentation/network/nwlistener). | [Retirer les annonces Bonjour et fermer les sockets d’écoute associées](https://developer.apple.com/documentation/uikit/preparing-your-ui-to-run-in-the-background) avant suspension. | [L’application devient inactive](https://developer.apple.com/documentation/uikit/uiapplication/didbecomeactivenotification). Prévoir une pause. | Aucun traitement pendant la suspension. | [Pas de réveil général sur connexion](https://developer.apple.com/forums/thread/685525). Rouvrir après fermeture forcée. |
| Android | Oui avec [ServerSocket](https://developer.android.com/develop/connectivity/wifi/use-nsd). | [Android peut arrêter le processus en cache](https://developer.android.com/guide/components/activities/process-lifecycle). Service de premier plan sous conditions. | Possible avec ce service actif. | [Doze](https://developer.android.com/training/monitoring-device-state/doze-standby) peut suspendre le réseau sur batterie, écran éteint et appareil immobile. | [L’arrêt manuel](https://developer.android.com/develop/background-work/services/fgs/handle-user-stopping) coupe aussi le service. Rouvrir l’application. |

Sous iOS, même une [tâche prolongée](https://developer.apple.com/documentation/backgroundtasks/bgcontinuedprocessingtask) peut être interrompue. Éviter de compter sur le seul flux audio du robot pour maintenir un serveur général actif via le [mode audio en arrière-plan](https://developer.apple.com/app-store/review/guidelines/#software-requirements).

Sous Android, [démarrer le service depuis l’application visible, avec notification](https://developer.android.com/develop/background-work/services/fgs/launch). Le démarrage en arrière-plan est restreint dès la cible API 31. Pour communiquer avec le robot, vérifier le type [`connectedDevice`](https://developer.android.com/develop/background-work/services/fgs/service-types#connected-device). Dès la cible API 34, déclarer ce type, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_CONNECTED_DEVICE` et remplir au moins un prérequis, par exemple `CHANGE_NETWORK_STATE` si son usage est justifié.

Limiter le maintien de l’écran allumé à la partie pour préserver la batterie ([iOS](https://developer.apple.com/documentation/uikit/uiapplication/isidletimerdisabled), [Android](https://developer.android.com/develop/background-work/background-tasks/awake/screen-on)).

## Réseau local (LAN) sans Internet

Avec les jeux et modèles préinstallés, les commandes, l’audio et le calcul peuvent rester sur le LAN. Sur le même segment, le serveur [annonce le service](https://components.espressif.com/components/espressif/mdns/versions/1.14.0/examples/query_advertise?language=en). Le client résout [le nom et le port](https://www.rfc-editor.org/rfc/rfc6763.html#section-5) par DNS-SD sur [mDNS](https://www.rfc-editor.org/rfc/rfc6762.html#section-3) (multicast, UDP 5353). Si seul le multicast échoue, proposer l’IP et le port par saisie ou QR code. Respecter les refus d’accès. L’[isolation Wi-Fi](https://documentation.meraki.com/Wireless/Operate_and_Maintain/How_Tos/Firewall_and_Traffic_Shaping/Wireless_Client_Isolation) peut aussi bloquer la connexion directe.

- **iOS 14+ et macOS 15+.** Une application ordinaire doit demander l’accès au réseau local pour [Bonjour ou une connexion TCP sortante](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy). La simple acceptation TCP entrante en est dispensée. L’exemption macOS des démons `launchd` ne couvre pas les agents utilisateur. Déclarer `NSLocalNetworkUsageDescription` et les types `NSBonjourServices`. Sur iOS, demander l’accès au premier plan et prévoir un droit supplémentaire en cas de multicast brut.
- **macOS.** Vérifier le [pare-feu](https://support.apple.com/guide/mac-help/change-firewall-settings-on-mac-mh11783/mac) et, si l’application est isolée par App Sandbox, les [droits serveur ou client](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.network.server).
- **Linux.** Vérifier la disponibilité d’[Avahi](https://avahi.org/) ou d’un équivalent et [limiter l’accès au port](https://ubuntu.com/server/docs/how-to/security/firewalls/) aux sources attendues.
- **Windows 10+.** [Publier](https://learn.microsoft.com/en-us/windows/win32/api/windns/nf-windns-dnsserviceregister) ou [chercher](https://learn.microsoft.com/en-us/windows/win32/api/windns/nf-windns-dnsservicebrowse) le service par DNS-SD. Limiter la [règle entrante](https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules) à l’application, au port et au profil réseau prévus.
- **Android.** Prévoir `INTERNET`. Sous Android 16, les restrictions spécifiques au réseau local sont à activer pour les essais. Sous [Android 17 avec cible API 37+](https://developer.android.com/privacy-and-security/local-network-permission), demander `ACCESS_LOCAL_NETWORK` à l’exécution pour l’accès général, y compris pour accepter une connexion TCP. Le [sélecteur NSD](https://developer.android.com/reference/android/net/nsd/NsdManager) peut limiter l’accès client au robot choisi.

## Accès distant par Tailscale

**Sans passerelle.** Dans cette étude, le K151 ne fait pas tourner Tailscale. Installer Tailscale uniquement sur l’hôte [ne rend pas le robot joignable à distance](https://tailscale.com/docs/reference/devices-without-tailscale). Le LAN reste utilisable sur place. [MagicDNS](https://tailscale.com/docs/features/magicdns) nomme les membres du réseau Tailscale. Ne pas compter sur les annonces `.local` à distance.

**Hôte distant → robot.** Un [routeur de sous-réseau Tailscale](https://tailscale.com/docs/features/subnet-routers) éveillé sur le LAN sert de passerelle. Il peut annoncer une route limitée à l’adresse du K151. Garder cette adresse stable, par exemple avec une réservation DHCP. Après approbation, macOS, Windows, iOS et Android l’acceptent par défaut. Sous Linux, l’accepter explicitement. [Autoriser séparément](https://tailscale.com/docs/reference/route-injection) l’accès au port du robot par son IP LAN ou un DNS privé. Avec la traduction d’adresse source (SNAT) par défaut, le robot voit l’IP de la passerelle et lui répond.

**Robot → hôte distant.** Cette annonce ne donne pas au K151 de route vers l’hôte. La passerelle peut [relayer le flux TCP](https://nginx.org/en/docs/stream/ngx_stream_proxy_module.html) vers un service précis sans terminer la session TLS. Pour une alternative sans relais applicatif, le [routage bidirectionnel](https://tailscale.com/docs/features/site-to-site) exige, lui, le transfert IP, une route vers l’IP Tailscale via la passerelle, une route de retour et des [droits ciblés](https://tailscale.com/docs/features/access-control/grants). Vérifier que l’hôte [accepte les connexions](https://tailscale.com/docs/features/client/manage-preferences). Si aucun des deux appareils n’exécute Tailscale, le montage intersites documenté emploie deux routeurs Linux sans SNAT.

**Contrôle.** La [coordination Tailscale](https://tailscale.com/docs/concepts/control-data-planes) gère les identités, clés publiques, adresses, routes et règles. La voix n’y transite pas. [En cas de panne](https://tailscale.com/docs/reference/coordination-server-down), des pairs connus et joignables peuvent encore communiquer avec des clés valides. Prévoir un démarrage autonome sur le LAN si Internet est coupé.

**Données.** [WireGuard](https://tailscale.com/docs/reference/connection-types) chiffre le trajet entre les clients Tailscale. La connexion passe d’abord par un [relais DERP](https://tailscale.com/docs/reference/derp-servers). Tailscale tente ensuite une liaison directe, puis un relais du réseau privé. À défaut, le trafic reste sur DERP. Les relais transmettent des paquets chiffrés et peuvent ajouter du délai. La [passerelle termine le tunnel](https://tailscale.com/docs/reference/kernel-vs-userspace-routers). WireGuard ne couvre donc pas le tronçon LAN du K151. Même en direct, la voix sort du LAN si l’hôte est distant.

## Comment protéger la partie

- Faire confirmer l’hôte et le trajet par l’adulte avant la capture et à chaque changement. Ne jamais basculer du LAN vers un trajet distant à l’insu de l’adulte. Signaler l’écoute sur le K151 et permettre son arrêt. Pour ne piloter que le jeu à distance, séparer les commandes du flux audio et garder le calcul sur place.
- Un [nom découvert](https://www.rfc-editor.org/rfc/rfc6762.html#section-22.1) ne prouve aucune identité. Appairer les appareils et [chiffrer l’échange en TLS avec authentification mutuelle](https://www.rfc-editor.org/rfc/rfc8446.html#section-1) jusqu’au robot. Exclure des journaux la voix et les transcriptions.
- Détecter les coupures avec les [messages Ping et Pong de WebSocket](https://www.rfc-editor.org/rfc/rfc6455.html#section-5.5.2) et un délai maximal. Sur coupure ou retrait de l’accord, arrêter le micro, supprimer l’audio incomplet et suspendre le tour. Après relance, rétablir l’écoute réseau, l’annonce et la connexion. Vérifier l’identité et l’accord avant de redemander la réponse. Ignorer les résultats tardifs.

## Essais proposés

- Essayer les deux sens avec le K151 et de l’audio synthétique sur chaque système. Démarrer hors Internet, refuser une autorisation, filtrer le multicast, changer de réseau, verrouiller, mettre en veille, réveiller et relancer. Mesurer la mémoire du K151, la consommation sur batterie, le délai de réaction après la parole et le temps de reprise. Vérifier qu’aucune réponse ne compte deux fois.
- Vérifier qu’aucun flux du jeu ne quitte le LAN en mode local. À distance, comparer l’absence de passerelle, une route sans autorisation, l’accès autorisé puis la coupure de la passerelle. Relever le [trajet réel avec `tailscale status`](https://tailscale.com/docs/reference/connection-types#determine-your-connection-type) pendant l’échange.

Les choix d’hébergement et de reprise se poursuivent dans [Où s’exécute le jeu et que fait Mayoli si la connexion se coupe ?](https://github.com/creolabshq/mayoli/issues/40)
