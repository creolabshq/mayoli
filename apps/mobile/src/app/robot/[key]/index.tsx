import { RobotScreen } from "../../../robot";
import { Alert, Card, Heading, Row, Text } from "../../../ui";
import { robotName, voiceText } from "../../../words";

const count = (many: number, one: string, several: string) => `${many} ${many > 1 ? several : one}`;

export default function Robot() {
  return (
    <RobotScreen>
      {({ key, reach, recallPending }, status) => {
        const params = { key };
        return (
          <>
            <Card>
              <Heading>{robotName(key)}</Heading>
              {reach === "online" && <Text>{voiceText(status)}</Text>}
              {reach === "online" && status.playing && <Text>Une partie est en cours.</Text>}
            </Card>
            {recallPending && (
              <Alert>
                Le robot n’a pas encore reçu les derniers rappels de Mayoli. Gardez cette
                application ouverte près de lui.
              </Alert>
            )}
            <Row
              detail={count(status.games.length, "jeu installé", "jeux installés")}
              href={{ pathname: "/robot/[key]/games", params }}
              title="Jeux du robot"
            />
            <Row
              detail="Qui comprend la voix, et par où elle passe"
              href={{ pathname: "/robot/[key]/voice", params }}
              title="Voix"
            />
            <Row
              detail={count(status.devices.length, "appareil autorisé", "appareils autorisés")}
              href={{ pathname: "/robot/[key]/devices", params }}
              title="Appareils"
            />
            <Row
              detail="Wi-Fi, adresse et mouvements"
              href={{ pathname: "/robot/[key]/settings", params }}
              title="Réglages du robot"
            />
          </>
        );
      }}
    </RobotScreen>
  );
}
