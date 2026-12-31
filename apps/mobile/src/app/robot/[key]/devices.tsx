import { RobotScreen } from "../../../robot";
import { Action, Card, Heading, Muted, Text } from "../../../ui";

export default function Devices() {
  return (
    <RobotScreen>
      {({ key, me }, { devices, host }) => (
        <>
          {devices.map(({ controller, id, name }) => (
            <Card key={id}>
              <Heading>{name}</Heading>
              <Muted>
                {[
                  controller ? "Peut configurer le robot" : "Ne peut rien configurer",
                  id === host && "Comprend la voix",
                  id === me && "Ce téléphone",
                ]
                  .filter(Boolean)
                  .join(". ")}
              </Muted>
              {id !== me && (
                <Action
                  command={{ type: "removeDevice", robot: key, device: id }}
                  hint={name}
                  label="Retirer cet appareil"
                />
              )}
            </Card>
          ))}
          <Text>
            Pour ajouter un appareil, ouvrez Mayoli dessus et faites le geste d’association sur le
            robot. La demande s’affichera ici.
          </Text>
        </>
      )}
    </RobotScreen>
  );
}
