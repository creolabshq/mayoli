import { useRouter } from "expo-router";

import { type RobotView, type Status, useMayoli } from "../../../native/core";
import { RobotScreen } from "../../../robot";
import { Action, Alert, Button, Card, Heading, Muted, Row, Text } from "../../../ui";
import { troubles } from "../../../words";

const Installed = ({ robot, status }: { robot: RobotView; status: Status }) => {
  const router = useRouter();
  return status.games.map((game) => (
    <Card key={game.id}>
      <Heading>{game.title}</Heading>
      <Muted>{`Version ${game.version}, par ${game.author}`}</Muted>
      {game.blocked && <Alert>{`Jeu bloqué par Mayoli : ${game.blocked}`}</Alert>}
      {game.id === status.next && <Text>Se lance au prochain réveil</Text>}
      {game.id !== status.next && !game.blocked && (
        <Action
          command={{ type: "chooseNext", robot: robot.key, game: game.id }}
          hint={game.title}
          label="Lancer au prochain réveil"
        />
      )}
      {game.settings && (
        <Button
          label="Régler le quiz"
          onPress={() =>
            router.push({
              pathname: "/robot/[key]/quiz",
              params: { key: robot.key, game: game.id },
            })
          }
        />
      )}
      <Action
        command={{ type: "removeGame", robot: robot.key, game: game.id }}
        hint={game.title}
        label="Retirer ce jeu"
      />
    </Card>
  ));
};

const Available = ({ robot }: { robot: RobotView }) => {
  const { library } = useMayoli();
  return robot.offers
    .filter(({ installed }) => !installed)
    .map((offer) => {
      const sheet = library.find(({ fingerprint }) => fingerprint === offer.fingerprint);
      return (
        sheet && (
          <Row
            detail={`Version ${sheet.version}, par ${sheet.author}. ${offer.trouble ? troubles[offer.trouble] : "Voir la fiche pour l’installer"}`}
            href={{ pathname: "/game/[fingerprint]", params: { fingerprint: sheet.fingerprint } }}
            key={sheet.fingerprint}
            title={sheet.title}
          />
        )
      );
    });
};

export default function RobotGames() {
  return (
    <RobotScreen>
      {(robot, status) => (
        <>
          <Installed robot={robot} status={status} />
          <Available robot={robot} />
          <Row detail="Trouver un jeu ou importer un fichier" href="/games" title="Tous les jeux" />
        </>
      )}
    </RobotScreen>
  );
}
