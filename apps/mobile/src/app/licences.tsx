import { FONT_COPYRIGHTS, FONT_LICENCE } from "../fonts-licence";
import { Card, Heading, Muted, Screen, Text } from "../ui";

export default function Licences() {
  return (
    <Screen>
      <Card>
        <Heading>Mayoli</Heading>
        <Text>
          Logiciel libre sous licence AGPL-3.0-or-later. Code source : github.com/creolabshq/mayoli
        </Text>
      </Card>
      <Card>
        <Heading>Polices Fredoka et Nunito</Heading>
        <Text>{FONT_COPYRIGHTS}</Text>
        <Muted accessibilityLanguage="en">{FONT_LICENCE}</Muted>
      </Card>
    </Screen>
  );
}
