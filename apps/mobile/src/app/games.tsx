import { Linking } from "react-native";

import { pickFiles } from "../files";
import { send, useMayoli } from "../native/core";
import { Button, Row, Screen, Text } from "../ui";

const OFFICIAL_GAMES = "https://github.com/creolabshq/mayoli/tree/main/modules";

const importFile = async () => {
  for (const path of await pickFiles(false)) send({ type: "import", path });
};

export default function Games() {
  const { library } = useMayoli();
  return (
    <Screen>
      {library.map(({ author, blocked, bundled, fingerprint, title, version }) => (
        <Row
          detail={[
            `Version ${version}, par ${author}`,
            bundled ? "Fourni avec Mayoli" : "Importé",
            blocked && "Bloqué par Mayoli",
          ]
            .filter(Boolean)
            .join(". ")}
          href={{ pathname: "/game/[fingerprint]", params: { fingerprint } }}
          key={fingerprint}
          title={title}
        />
      ))}
      <Button
        hint="Ouvre les dossiers officiels de Mayoli dans le navigateur"
        label="Trouver un jeu"
        onPress={() => Linking.openURL(OFFICIAL_GAMES)}
      />
      <Button
        hint="Choisit un fichier .mayoli sur ce téléphone, sans Internet"
        label="Importer un fichier"
        onPress={importFile}
      />
      <Text>
        Ce téléphone vérifie la signature de chaque fichier, puis le transmet au robot. Il ne lance
        jamais un jeu.
      </Text>
    </Screen>
  );
}
