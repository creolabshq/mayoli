import { pickFiles } from "../../../files";
import {
  type Network,
  type RobotView,
  type Status,
  send,
  useMayoli,
  type Voice as VoiceState,
} from "../../../native/core";
import { RobotScreen } from "../../../robot";
import { Action, Alert, Button, Card, Heading, Muted, Strong, Text } from "../../../ui";
import { fileSize, hostTroubles, networks, voiceText } from "../../../words";

const Host = ({ robot, status }: { robot: RobotView; status: Status }) => (
  <Card>
    <Heading>Appareil qui comprend la voix</Heading>
    <Text>
      Le robot lui envoie les réponses de l’enfant. Choisissez un ordinateur, ou ce téléphone s’il a
      assez de mémoire.
    </Text>
    {status.devices.map(({ id, name }) => {
      const label = id === robot.me ? `« ${name} » (ce téléphone)` : `« ${name} »`;
      return id === status.host ? (
        <Strong key={id}>{label}, choisi</Strong>
      ) : (
        <Action
          command={{ type: "selectHost", robot: robot.key, device: id }}
          hint="Les accords pour la voix seront à redonner."
          key={id}
          label={`Choisir ${label}`}
        />
      );
    })}
    {status.invitation ? (
      <>
        <Text>Dans Mayoli sur l’ordinateur, saisissez ce code dans les deux minutes :</Text>
        <Text
          accessibilityLabel={status.invitation.code.split("").join(" ")}
          selectable
          style={{ fontSize: 34, letterSpacing: 4, lineHeight: 42, textAlign: "center" }}
        >
          {status.invitation.code}
        </Text>
      </>
    ) : (
      <Action command={{ type: "inviteHost", robot: robot.key }} label="Inviter un ordinateur" />
    )}
  </Card>
);

const importModels = async () => {
  const paths = await pickFiles(true);
  if (paths.length > 0) send({ type: "importVoice", paths });
};

const Import = () => (
  <Button
    hint="Choisit les fichiers déjà enregistrés sur ce téléphone, sans Internet"
    label="Importer les fichiers"
    onPress={importModels}
  />
);

const Missing = ({ received, size }: Omit<VoiceState, "stage">) => (
  <>
    <Text>
      {`Les fichiers pèsent ${fileSize(size)} et restent sur ce téléphone. Ensuite, la voix et l’IA fonctionnent sans Internet.`}
    </Text>
    {received > 0 && <Muted>{`${fileSize(received)} déjà enregistrés`}</Muted>}
    <Action
      command={{ type: "prepareVoice" }}
      hint={`Télécharge ${fileSize(size - received)}. Préférez le Wi-Fi.`}
      label={received > 0 ? "Reprendre la préparation" : "Préparer la voix et l’IA"}
      main
    />
    <Import />
  </>
);

const nextStep = ({ next, routes }: Status) => {
  if (!routes.lan && !routes.tailscale) return "Autorisez maintenant la voix ci-dessous.";
  if (!next) return "Installez maintenant un jeu sur le robot.";
  return "Le chargement commence quand le robot répond.";
};

const Preparation = ({ status }: { status: Status }) => {
  const { stage, ...files } = useMayoli().voice;
  const { received, size } = files;
  return (
    <Card>
      <Heading>Voix et IA sur ce téléphone</Heading>
      {stage === "missing" && <Missing {...files} />}
      {stage === "preparing" && (
        <>
          <Text>
            {`${fileSize(received)} sur ${fileSize(size)}. Gardez cette application ouverte.`}
          </Text>
          <Action command={{ type: "stopPreparing" }} label="Arrêter la préparation" />
        </>
      )}
      {stage === "stored" && <Text>{`Fichiers prêts. ${nextStep(status)}`}</Text>}
      {stage === "loading" && <Text>Chargement de la voix et de l’IA…</Text>}
      {stage === "ready" && (
        <Text>
          Prêt. Pendant une partie, gardez cette application ouverte. L’écran reste allumé.
        </Text>
      )}
      {typeof stage === "object" && (
        <>
          <Alert>{hostTroubles[stage.failed]}</Alert>
          {stage.failed === "models" ? (
            <>
              <Action command={{ type: "prepareVoice" }} label="Préparer à nouveau" main />
              <Import />
            </>
          ) : (
            <Action command={{ type: "retryVoice" }} label="Réessayer" main />
          )}
        </>
      )}
    </Card>
  );
};

const Trial = ({ robot, status }: { robot: RobotView; status: Status }) => {
  const { host, playing, routes, trial } = status;
  if (host === null || (!routes.lan && !routes.tailscale)) return null;
  const running = trial === "running";
  return (
    <Card>
      <Heading>Essai</Heading>
      <Text>
        Le robot envoie une phrase synthétique à l’appareil choisi et attend sa réponse. Le micro
        reste coupé.
      </Text>
      {trial === "passed" && <Strong>Essai réussi. La voix et l’IA répondent au robot.</Strong>}
      {trial !== null && typeof trial === "object" && <Alert>{hostTroubles[trial.failed]}</Alert>}
      <Action
        command={{ type: "rehearse", robot: robot.key }}
        disabled={running || playing}
        label={running ? "Essai en cours…" : "Tester"}
      />
    </Card>
  );
};

type RouteProps = { network: Network; robot: RobotView; status: Status };

const Route = ({ network, robot, status }: RouteProps) => {
  const { allow, detail, name, withdraw } = networks[network];
  const { host } = status;
  const allowed = status.routes[network];
  if (host === null) return null;
  const target = { robot: robot.key, host, network };
  return (
    <Card>
      <Heading>{name}</Heading>
      <Text>{detail}</Text>
      <Muted>{allowed ? "Autorisé" : "Pas autorisé"}</Muted>
      {allowed ? (
        <Action command={{ type: "revoke", ...target }} label={withdraw} />
      ) : (
        <Action
          command={{ type: "authorize", ...target, revision: status.revision }}
          disabled={status.alert}
          label={allow}
        />
      )}
    </Card>
  );
};

export default function Voice() {
  return (
    <RobotScreen>
      {(robot, status) => (
        <>
          <Card>
            <Text>{voiceText(status)}</Text>
          </Card>
          <Host robot={robot} status={status} />
          {robot.me !== null && status.host === robot.me && <Preparation status={status} />}
          <Route network="lan" robot={robot} status={status} />
          <Route network="tailscale" robot={robot} status={status} />
          <Trial robot={robot} status={status} />
        </>
      )}
    </RobotScreen>
  );
}
