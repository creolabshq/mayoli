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

const Form = ({ robot, game, saved }: { robot: RobotView; game: string; saved: Settings }) => {
  const { levels } = useMayoli();
  const [settings, setSettings] = useState(saved);
  const set = (change: Partial<Settings>) => setSettings({ ...settings, ...change });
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
          onChange={(hints) => set({ hints, points_after_hint: hints })}
          options={[
            { value: 1, label: "Oui, sans perdre le point" },
            { value: 0, label: "Non" },
          ]}
          value={settings.hints > 0 ? 1 : 0}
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
