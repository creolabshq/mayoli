import { useRouter } from "expo-router";
import { useEffect, useState } from "react";

import { send, useMayoli } from "../native/core";
import { Address } from "../robot";
import { Action, Alert, Button, Card, Choice, Field, Heading, Screen, Text } from "../ui";
import { WifiForm } from "../wifi";
import { reachText, troubles } from "../words";

const RobotWifi = () => {
  const [password, setPassword] = useState("");
  return (
    <Card>
      <Heading>1. Rejoindre le robot</Heading>
      <Text>
        Faites le geste d’association sur le robot. Il affiche un code et le mot de passe de son
        Wi-Fi provisoire.
      </Text>
      <Field
        autoComplete="off"
        label="Mot de passe du Wi-Fi provisoire"
        onChangeText={setPassword}
        value={password}
      />
      <Action
        command={{ type: "joinRobotWifi", password }}
        disabled={password.trim().length === 0}
        label="Rejoindre le Wi-Fi du robot"
      />
      <Text>
        Si le téléphone ne le trouve pas, ouvrez ses réglages Wi-Fi, choisissez le réseau qui
        commence par « Mayoli- », puis revenez ici.
      </Text>
    </Card>
  );
};

export default function Pair() {
  const router = useRouter();
  const { pairing, robots } = useMayoli();
  const [fresh, setFresh] = useState(true);
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [address, setAddress] = useState("");
  useEffect(() => {
    send({ type: "closePairing" });
    return () => send({ type: "closePairing" });
  }, []);

  const joined = typeof pairing === "object" && pairing && "joined" in pairing && pairing.joined;
  const failed = typeof pairing === "object" && pairing && "failed" in pairing && pairing.failed;
  const robot = robots.find(({ key }) => key === joined);
  const arrived = robot && (!fresh || robot.status?.address) ? robot.key : null;
  useEffect(() => {
    if (arrived) router.replace({ pathname: "/robot/[key]", params: { key: arrived } });
  }, [arrived, router]);

  if (robot) {
    return (
      <Screen>
        <Card>
          <Heading>3. Donner le Wi-Fi de la maison</Heading>
          <Text>Le robot est associé. Il lui faut maintenant le Wi-Fi de la maison.</Text>
          <WifiForm robot={robot.key} />
        </Card>
        {robot.reach === "offline" && (
          <>
            <Alert>{reachText(robot)}</Alert>
            <Address robot={robot} />
          </>
        )}
      </Screen>
    );
  }

  const digits = code.replaceAll(/\D/g, "");
  const running = pairing === "connecting" || pairing === "waiting";
  return (
    <Screen>
      <Choice
        disabled={running}
        label="Où est le robot ?"
        onChange={setFresh}
        options={[
          { value: true, label: "Nouveau, ou remis à zéro" },
          { value: false, label: "Déjà sur le Wi-Fi de la maison" },
        ]}
        value={fresh}
      />
      {fresh && <RobotWifi />}
      <Card>
        <Heading>{fresh ? "2. Saisir le code" : "Saisir le code"}</Heading>
        {!fresh && (
          <>
            <Text>Faites le geste d’association sur le robot. Il affiche un code.</Text>
            <Field
              hint="Elle figure dans les réglages du robot, sur un appareil déjà autorisé."
              inputMode="url"
              label="Adresse du robot"
              onChangeText={setAddress}
              value={address}
            />
          </>
        )}
        <Field
          hint="Il sert une seule fois, pendant deux minutes."
          inputMode="numeric"
          label="Code à 6 chiffres"
          maxLength={7}
          onChangeText={setCode}
          value={code}
        />
        <Field
          autoCapitalize="sentences"
          hint="Il apparaît dans la liste des appareils autorisés."
          label="Nom de ce téléphone"
          maxLength={40}
          onChangeText={setName}
          value={name}
        />
        {failed && <Alert>{troubles[failed]}</Alert>}
        {pairing === "connecting" && <Alert>Connexion au robot…</Alert>}
        {pairing === "waiting" && (
          <Alert>Autorisez maintenant ce téléphone depuis un appareil déjà associé.</Alert>
        )}
        <Action
          command={{ type: "pair", address: fresh ? null : address.trim(), code: digits, name }}
          disabled={
            running || digits.length !== 6 || !name.trim() || (!fresh && address.trim() === "")
          }
          label="Associer"
          main
        />
        {running && <Button label="Annuler" onPress={() => router.back()} />}
      </Card>
    </Screen>
  );
}
