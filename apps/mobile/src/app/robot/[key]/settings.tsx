import { send } from "../../../native/core";
import { Address, Forget, RobotScreen } from "../../../robot";
import { Card, Choice, Heading, Text } from "../../../ui";
import { WifiForm } from "../../../wifi";

export default function Settings() {
  return (
    <RobotScreen>
      {(robot, status) => (
        <>
          <Card>
            <Choice
              label="Mouvements et réactions"
              onChange={(calm) => send({ type: "setCalm", robot: robot.key, calm })}
              options={[
                { value: false, label: "Habituels" },
                { value: true, label: "Réduits", detail: "Le robot bouge et réagit moins." },
              ]}
              value={status.calm}
            />
          </Card>
          <Card>
            <Heading>Wi-Fi de la maison</Heading>
            <Text>Le robot quittera son réseau actuel pour rejoindre celui-ci.</Text>
            <WifiForm robot={robot.key} />
          </Card>
          <Address robot={robot} />
          <Forget robot={robot.key} />
        </>
      )}
    </RobotScreen>
  );
}
