import { useLocalSearchParams, useRouter } from "expo-router";
import { type ReactNode, useState } from "react";
import { Alert as Dialog } from "react-native";

import { type Change, type RobotView, type Status, send, useRobot } from "./native/core";
import { Action, Alert, Button, Card, Field, Heading, Muted, Screen, Strong, Text } from "./ui";
import { changeText, reachText, troubles } from "./words";

const Candidate = ({ robot, status }: { robot: string; status: Status }) => {
  const { candidate } = status;
  if (!candidate) return null;
  const { controller, key, name } = candidate;
  return (
    <Card>
      <Heading>Nouvelle demande</Heading>
      <Text>
        {controller
          ? `« ${name} » demande à configurer ce robot.`
          : `« ${name} » demande à comprendre la voix. Il ne pourra rien configurer.`}
      </Text>
      <Action command={{ type: "approve", robot, key }} label={`Autoriser « ${name} »`} main />
      <Action command={{ type: "refuse", robot, key }} label="Refuser" />
    </Card>
  );
};

const waiting = (online: boolean, playing: boolean) => {
  if (!online) return "En attente. Le changement s’appliquera quand le robot répondra.";
  if (playing) return "En attente de la fin de la partie.";
  return "Application en cours…";
};

export const Planned = ({ change, view }: { change: Change; view: RobotView }) => {
  const label = changeText(change);
  const target = { robot: view.key, change: change.id };
  const online = view.reach === "online";
  const playing = "game" in change.plan && view.status?.playing === true;
  return (
    <>
      <Strong>{label}</Strong>
      {change.trouble ? (
        <Alert>{troubles[change.trouble]}</Alert>
      ) : (
        <Muted>{waiting(online, playing)}</Muted>
      )}
      {change.trouble && (
        <Action
          command={{ type: "apply", ...target, stop: false }}
          hint={label}
          label="Réessayer"
        />
      )}
      {online && playing && (
        <Action
          command={{ type: "apply", ...target, stop: true }}
          hint={`${label}. La partie en cours s’arrête.`}
          label="Arrêter et appliquer"
        />
      )}
      <Action command={{ type: "cancel", ...target }} hint={label} label="Annuler ce changement" />
    </>
  );
};

export const Address = ({ robot }: { robot: RobotView }) => {
  const [address, setAddress] = useState(robot.address);
  const reported = robot.status?.address;
  return (
    <Card>
      <Heading>Adresse sur le réseau</Heading>
      {reported && <Text selectable>{`Donnée par le robot : ${reported}`}</Text>}
      <Field
        hint="Ce téléphone l’essaie si le robot reste introuvable."
        inputMode="url"
        label="Adresse de secours"
        onChangeText={setAddress}
        value={address}
      />
      <Action
        command={{ type: "setAddress", robot: robot.key, address }}
        disabled={["", robot.address].includes(address.trim())}
        label="Enregistrer l’adresse"
      />
    </Card>
  );
};

export const Forget = ({ robot }: { robot: string }) => {
  const router = useRouter();
  const ask = () =>
    Dialog.alert(
      "Oublier ce robot ?",
      "Ce téléphone ne pourra plus le configurer. Si le robot est éteint, il gardera ce téléphone dans sa liste.",
      [
        { text: "Annuler", style: "cancel" },
        {
          text: "Oublier",
          style: "destructive",
          onPress: () => {
            send({ type: "forget", robot });
            router.dismissAll();
          },
        },
      ],
    );
  return <Button label="Oublier ce robot" onPress={ask} />;
};

type RobotScreenProps = { children: (view: RobotView, status: Status) => ReactNode };

export const RobotScreen = ({ children }: RobotScreenProps) => {
  const { key } = useLocalSearchParams<{ key: string }>();
  const view = useRobot(key);
  if (!view) {
    return (
      <Screen>
        <Text>Ce robot n’est plus associé à ce téléphone.</Text>
      </Screen>
    );
  }
  const { changes, reach, recallPending, status } = view;
  return (
    <Screen>
      {reach !== "online" && <Alert>{reachText(view)}</Alert>}
      {recallPending && (
        <Alert>
          Le robot n’a pas encore reçu les derniers rappels de Mayoli. Gardez cette application
          ouverte près de lui.
        </Alert>
      )}
      {status && <Candidate robot={view.key} status={status} />}
      {changes.length > 0 && (
        <Card>
          <Heading>Changements prévus</Heading>
          {changes.map((change) => (
            <Planned change={change} key={change.id} view={view} />
          ))}
        </Card>
      )}
      {status ? (
        children(view, status)
      ) : (
        <>
          <Text>Les réglages apparaîtront à la connexion.</Text>
          <Address robot={view} />
          <Forget robot={view.key} />
        </>
      )}
    </Screen>
  );
};
