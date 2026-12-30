import { useLocalSearchParams, useRouter } from "expo-router";
import { Linking } from "react-native";

import { type Offer, type RobotView, type Sheet, send, useMayoli } from "../../native/core";
import { Planned } from "../../robot";
import { Action, Alert, Button, Card, Heading, Muted, Screen, Strong, Text } from "../../ui";
import { languageName, megabytes, robotName, troubles } from "../../words";

const Fact = ({ name, value }: { name: string; value: string }) => (
  <Text selectable>
    <Strong>{name} : </Strong>
    {value}
  </Text>
);

type InstallProps = { offer: Offer; robot: RobotView; sheet: Sheet };

const Install = ({ offer, robot, sheet }: InstallProps) => {
  const planned = robot.changes.find(
    ({ plan }) => plan.type === "install" && plan.fingerprint === sheet.fingerprint,
  );
  if (planned) return <Planned change={planned} view={robot} />;
  if (offer.installed) return <Muted>Installé</Muted>;
  if (offer.trouble) return <Muted>{troubles[offer.trouble]}</Muted>;
  const update = robot.status?.games.some(({ id }) => id === sheet.id);
  return (
    <Action
      command={{ type: "install", robot: robot.key, fingerprint: sheet.fingerprint }}
      hint={robotName(robot.key)}
      label={update ? `Mettre à jour vers la version ${sheet.version}` : "Installer"}
    />
  );
};

export default function Game() {
  const router = useRouter();
  const { fingerprint } = useLocalSearchParams<{ fingerprint: string }>();
  const { library, robots } = useMayoli();
  const sheet = library.find((other) => other.fingerprint === fingerprint);
  if (!sheet) {
    return (
      <Screen>
        <Text>Ce jeu n’est plus sur ce téléphone.</Text>
      </Screen>
    );
  }
  const { reportUrl } = sheet;
  const official = library.some((other) => other.bundled && other.authorKey === sheet.authorKey);
  return (
    <Screen>
      <Card>
        <Heading>{sheet.title}</Heading>
        <Muted>{`Version ${sheet.version}, par ${sheet.author}`}</Muted>
        {sheet.blocked && <Alert>{`Jeu bloqué par Mayoli : ${sheet.blocked}`}</Alert>}
        <Text>{sheet.changes}</Text>
        <Fact name="Âge" value={`dès ${sheet.minimumAge} ans`} />
        <Fact name="Langue" value={languageName(sheet.language)} />
        <Fact name="Lecture" value={sheet.readingRequired ? "nécessaire" : "pas nécessaire"} />
        <Fact name="Matériel" value={sheet.hardware} />
        <Fact name="Taille" value={megabytes(sheet.size)} />
        {!official && (
          <Text>
            La signature prouve que ce fichier vient de son auteur et n’a pas changé. Mayoli n’a pas
            vérifié ce jeu.
          </Text>
        )}
      </Card>
      {robots.map((robot) => {
        const offer = robot.offers.find((other) => other.fingerprint === fingerprint);
        return (
          offer && (
            <Card key={robot.key}>
              <Heading>{robotName(robot.key)}</Heading>
              <Install offer={offer} robot={robot} sheet={sheet} />
            </Card>
          )
        );
      })}
      <Card>
        <Heading>Référence</Heading>
        <Fact name="Jeu" value={`${sheet.id}, version ${sheet.version}`} />
        <Fact name="Clé de l’auteur" value={sheet.authorKey} />
        <Fact name="Empreinte du fichier" value={sheet.fingerprint} />
        {reportUrl && (
          <>
            <Text>
              Pour signaler un problème à l’auteur, indiquez cette référence. Mayoli n’envoie rien.
            </Text>
            <Button
              hint="Ouvre la page de l’auteur dans le navigateur"
              label="Signaler un problème"
              onPress={() => Linking.openURL(reportUrl)}
            />
          </>
        )}
      </Card>
      {!sheet.bundled && (
        <Button
          hint={sheet.title}
          label="Retirer de ce téléphone"
          onPress={() => {
            send({ type: "discard", fingerprint });
            router.back();
          }}
        />
      )}
    </Screen>
  );
}
