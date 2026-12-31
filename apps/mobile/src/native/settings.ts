export type Settings = {
  questions: number;
  difficulty: "easy" | "medium" | "hard";
  attempts: number;
  hints: number;
  points_after_hint: number;
};
