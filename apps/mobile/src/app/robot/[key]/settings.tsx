import { useState } from "react";

import { send } from "../../../native/core";
import { Forget, RobotScreen } from "../../../robot";
import { Action, Card, Choice, Field, Heading, Text } from "../../../ui";
import { WifiForm } from "../../../wifi";

const Address = ({ robot, saved }: { robot: string; saved: string }) => {
  const [address, setAddress] = useState(saved);
  return (
    <Card>
      <Heading>Adresse sur le réseau</Heading>
      <Field
        hint="Utile si le robot reste introuvable, ou pour associer un autre téléphone."
        inputMode="url"
        label="Adresse du robot"
        onChangeText={setAddress}
        value={address}
      />
      <Action
        command={{ type: "setAddress", robot, address }}
        disabled={address.trim() === "" || address === saved}
        label="Enregistrer l’adresse"
      />
    </Card>
  );
};

export default function Settings() {
  return (
    <RobotScreen>
      {({ address, key }, status) => (
        <>
          <Card>
            <Choice
              label="Mouvements et réactions"
              onChange={(calm) => send({ type: "setCalm", robot: key, calm })}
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
            <WifiForm robot={key} />
          </Card>
          <Address robot={key} saved={status.address ?? address} />
          <Forget robot={key} />
        </>
      )}
    </RobotScreen>
  );
}
