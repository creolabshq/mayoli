import { useLocalSearchParams } from "expo-router";
import { useState } from "react";

import { type RobotView, type Settings, useMayoli } from "../../../native/core";
import { RobotScreen } from "../../../robot";
import { Action, Card, Choice, Text } from "../../../ui";

const upTo = (most: number, from = 1) =>
  Array.from({ length: most - from + 1 }, (_, index) => ({
    value: index + from,
    label: String(index + from),
  }));

const hintSettings = {
  free: { hints: 1, points_after_hint: 1 },
  costly: { hints: 1, points_after_hint: 0 },
  none: { hints: 0, points_after_hint: 0 },
};

const hintChoice = ({ hints, points_after_hint }: Settings) => {
  if (hints === 0) return "none";
  return points_after_hint === 0 ? "costly" : "free";
};

const Form = ({ robot, game, saved }: { robot: RobotView; game: string; saved: Settings }) => {
  const { levels } = useMayoli();
  const [changes, setChanges] = useState<Partial<Settings>>({});
  const settings = { ...saved, ...changes };
  const set = (change: Partial<Settings>) => setChanges({ ...changes, ...change });
  const questions = Math.min(settings.questions, levels[settings.difficulty]);
  return (
    <>
      <Card>
        <Choice
          label="Difficulté"
          onChange={(difficulty) => set({ difficulty })}
          options={[
            { value: "easy", label: "Facile" },
            { value: "medium", label: "Moyenne" },
            { value: "hard", label: "Difficile" },
          ]}
          value={settings.difficulty}
        />
      </Card>
      <Card>
        <Choice
          label="Nombre de questions"
          onChange={(value) => set({ questions: value })}
          options={upTo(levels[settings.difficulty])}
          value={questions}
        />
      </Card>
      <Card>
        <Choice
          label="Essais par question"
          onChange={(attempts) => set({ attempts })}
          options={upTo(3)}
          value={settings.attempts}
        />
      </Card>
      <Card>
        <Choice
          label="Indice après une erreur"
          onChange={(hint) => set(hintSettings[hint])}
          options={[
            { value: "free", label: "Oui, sans perdre le point" },
            { value: "costly", label: "Oui, mais sans point ensuite" },
            { value: "none", label: "Non" },
          ]}
          value={hintChoice(settings)}
        />
      </Card>
      <Action
        command={{ type: "tune", robot: robot.key, game, settings: { ...settings, questions } }}
        label="Enregistrer"
        main
      />
    </>
  );
};

export default function Quiz() {
  const { game } = useLocalSearchParams<{ game: string }>();
  return (
    <RobotScreen>
      {(robot, status) => {
        const saved = status.games.find(({ id }) => id === game)?.settings;
        return saved ? (
          <Form game={game} robot={robot} saved={saved} />
        ) : (
          <Text>Ce jeu n’a pas de réglages.</Text>
        );
      }}
    </RobotScreen>
  );
}
