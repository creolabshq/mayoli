import type { Change, HostTrouble, Network, RobotView, Status, Trouble } from "./native/core";

export const troubles: Record<Trouble, string> = {
  unreachable: "Le robot ne répond pas. Vérifiez qu’il est allumé et sur le même Wi-Fi.",
  consent:
    "Rien n’a changé. Confirmez avec le verrouillage de ce téléphone, ou activez-le d’abord.",
  file: "Ce fichier n’est plus lisible sur ce téléphone.",
  storage: "L’enregistrement a échoué. Réessayez.",
  gesture: "Faites d’abord le geste d’association sur le robot pour obtenir un nouveau code.",
  code: "Ce code ne convient pas. Relisez-le sur le robot.",
  refused: "La demande a été refusée ou le code a expiré.",
  full: "Quatre appareils contrôlent déjà ce robot. Retirez-en un d’abord.",
  access: "Ce téléphone n’a plus accès au robot.",
  outdated: "Les accès ont changé entre-temps. Vérifiez-les, puis recommencez.",
  playing: "Une partie est en cours sur le robot.",
  wifi: "La connexion au Wi-Fi a échoué. Vérifiez le nom et le mot de passe.",
  changed: "Le robot a changé depuis. Vérifiez, puis réessayez.",
  damaged: "Ce fichier est abîmé ou n’est pas un jeu Mayoli signé.",
  contract: "Ce robot ne sait pas encore faire tourner ce jeu.",
  author: "Un autre auteur a déjà signé ce jeu sur ce robot. Lui seul peut le mettre à jour.",
  version: "Le robot a déjà cette version ou une plus récente.",
  capability: "Il manque au robot du matériel pour ce jeu.",
  size: "Ce fichier est trop lourd.",
  space: "Le robot n’a plus assez de place. Retirez un jeu.",
  recalled: "Mayoli a rappelé ce jeu. Il ne peut plus être installé.",
  incompatible: "Ce jeu ne fonctionne pas avec ce robot.",
  settings: "Ces réglages ne vont pas ensemble.",
  launch: "Le jeu n’a pas démarré sur le robot. La version précédente reste en place.",
  planned: "Annulez d’abord l’installation prévue sur un robot.",
  host: "L’appareil qui comprend la voix ne répond pas. Ouvrez Mayoli dessus et gardez l’écran allumé.",
  models: "Un fichier de la voix ou de l’IA manque ou n’est pas le bon. Préparez-les à nouveau.",
  download: "Le téléchargement s’est arrêté. Vérifiez la connexion, puis reprenez.",
  processor:
    "Ce téléphone est trop ancien pour comprendre la voix. Choisissez un autre appareil. Vous pouvez toujours régler le robot.",
};

export const hostTroubles: Record<HostTrouble, string> = {
  busy: "Hôte déjà occupé par une autre partie. Attendez la fin, puis réessayez.",
  memory:
    "L’appareil qui comprend la voix manque de mémoire. Fermez ses autres applications, puis réessayez. Sinon, choisissez un autre appareil. Vous pouvez toujours régler le robot.",
  models:
    "La voix et l’IA n’ont pas démarré sur l’appareil choisi. Préparez à nouveau ses fichiers. Si cela recommence, choisissez un autre appareil.",
  game: "L’appareil qui comprend la voix n’a pas le même jeu que le robot. Importez-y ce jeu.",
  silent: "L’appareil qui comprend la voix n’a pas répondu à temps. Réessayez.",
};

export const networks: Record<
  Network,
  { name: string; detail: string; allow: string; withdraw: string }
> = {
  lan: {
    name: "Réseau de la maison",
    detail: "La voix reste entre le robot et l’appareil choisi, sur le Wi-Fi de la maison.",
    allow: "Autoriser la voix sur le réseau de la maison",
    withdraw: "Retirer l’accord pour le réseau de la maison",
  },
  tailscale: {
    name: "Tailscale",
    detail: "La voix peut quitter la maison. Elle reste chiffrée entre les deux appareils.",
    allow: "Autoriser la voix par Tailscale",
    withdraw: "Retirer l’accord pour Tailscale",
  },
};

export const robotName = (key: string) => `Robot ${key.slice(0, 4).toUpperCase()}`;

export const reachText = ({ reach }: RobotView) =>
  ({
    searching: "Recherche du robot…",
    online: "Connecté",
    offline: "Hors ligne",
    removed: "Ce téléphone n’a plus accès à ce robot.",
  })[reach];

export const voiceText = ({ alert, hostTrouble, listening, routes }: Status) => {
  if (alert) return "Voix coupée. Un adulte doit vérifier l’appareil qui comprend la voix.";
  if (listening) return "Mayoli écoute";
  if (hostTrouble) return hostTroubles[hostTrouble];
  if (routes.lan || routes.tailscale)
    return "Micro autorisé. Il s’ouvre seulement quand Mayoli écoute.";
  return "Voix pas encore autorisée";
};

export const changeText = ({ plan }: Change) => {
  switch (plan.type) {
    case "install":
      return `Installer « ${plan.title} », version ${plan.version}`;
    case "removeGame":
      return `Retirer « ${plan.title} »`;
    case "revoke":
      return `Retirer l’accord pour la voix : ${networks[plan.network].name}`;
    case "removeDevice":
      return `Retirer l’accès de « ${plan.name} »`;
  }
};

export const languageName = (code: string) => (code === "fr" ? "français" : code);

export const fileSize = (size: number) => {
  const [unit, name] = size < 1_000_000_000 ? [1_000_000, "Mo"] : [1_000_000_000, "Go"];
  return `${(size / unit).toLocaleString("fr-FR", { maximumFractionDigits: 2 })} ${name}`;
};
