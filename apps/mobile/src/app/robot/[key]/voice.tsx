import type { Network, RobotView, Status } from "../../../native/core";
import { RobotScreen } from "../../../robot";
import { Action, Card, Heading, Muted, Strong, Text } from "../../../ui";
import { networks, voiceText } from "../../../words";

const Host = ({ robot, status }: { robot: RobotView; status: Status }) => {
  const others = status.devices.filter(({ id }) => id !== robot.me);
  return (
    <Card>
      <Heading>Appareil qui comprend la voix</Heading>
      <Text>
        Ce téléphone ne fait que configurer. Choisissez l’ordinateur qui comprendra les réponses de
        l’enfant.
      </Text>
      {others.map(({ id, name }) =>
        id === status.host ? (
          <Strong key={id}>{name}, choisi</Strong>
        ) : (
          <Action
            command={{ type: "selectHost", robot: robot.key, device: id }}
            hint="Les accords pour la voix seront à redonner."
            key={id}
            label={`Choisir « ${name} »`}
          />
        ),
      )}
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
};

type RouteProps = { network: Network; robot: RobotView; status: Status; host: number };

const Route = ({ network, robot, status, host }: RouteProps) => {
  const { allow, detail, name, withdraw } = networks[network];
  const allowed = status.routes[network];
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
          {status.host !== null && status.host !== robot.me && (
            <>
              <Route host={status.host} network="lan" robot={robot} status={status} />
              <Route host={status.host} network="tailscale" robot={robot} status={status} />
            </>
          )}
        </>
      )}
    </RobotScreen>
  );
}
