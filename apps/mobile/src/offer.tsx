import type { Offer, RobotView, Sheet } from "./native/core";
import { Action, Muted } from "./ui";
import { troubles } from "./words";

type InstallProps = { offer: Offer; robot: RobotView; sheet: Sheet; label?: string };

export const Install = ({ offer, robot, sheet, label }: InstallProps) => {
  if (offer.installed) return <Muted>Installé</Muted>;
  if (offer.trouble) return <Muted>{troubles[offer.trouble]}</Muted>;
  const update = robot.status?.games.some(({ id }) => id === sheet.id);
  return (
    <Action
      command={{ type: "install", robot: robot.key, fingerprint: sheet.fingerprint }}
      hint={sheet.title}
      label={label ?? (update ? `Mettre à jour vers la version ${sheet.version}` : "Installer")}
    />
  );
};
