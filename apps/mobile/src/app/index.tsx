import { useRouter } from "expo-router";

import { type RobotView, useMayoli } from "../native/core";
import { Button, Card, Heading, Row, Screen, Text } from "../ui";
import { reachText, robotName, voiceText } from "../words";

const summary = (robot: RobotView) =>
  robot.reach === "online" && robot.status
    ? `${reachText(robot)}. ${voiceText(robot.status)}`
    : reachText(robot);

export default function Robots() {
  const router = useRouter();
  const { robots } = useMayoli();
  return (
    <Screen>
      {robots.length === 0 && (
        <Card>
          <Heading>Bienvenue</Heading>
          <Text>
            Associez votre robot pour choisir ses jeux et les appareils autorisés. Ce téléphone ne
            fait que configurer : il n’écoute jamais.
          </Text>
        </Card>
      )}
      {robots.map((robot) => (
        <Row
          detail={summary(robot)}
          href={{ pathname: "/robot/[key]", params: { key: robot.key } }}
          key={robot.key}
          title={robotName(robot.key)}
        />
      ))}
      <Button
        label="Associer un robot"
        main={robots.length === 0}
        onPress={() => router.push("/pair")}
      />
      <Row detail="Fiches, import et recherche" href="/games" title="Jeux" />
      <Row href="/licences" title="Licences" />
    </Screen>
  );
}
