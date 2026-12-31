import { fireEvent, screen } from "@testing-library/react-native";
import { getDocumentAsync } from "expo-document-picker";
import { useKeepAwake } from "expo-keep-awake";
import { renderRouter } from "expo-router/testing-library";
import { Alert, Linking } from "react-native";

import type { RobotView, State, Status } from "../src/native/core";
import { colors } from "../src/theme";
import { empty, publish, robot, sent, sheet, store, withRobot } from "./mayoli";

jest.mock("expo-document-picker", () => ({ getDocumentAsync: jest.fn() }));
jest.mock("expo-keep-awake", () => ({ useKeepAwake: jest.fn() }));

const show = (state: State | null, initialUrl: string) => {
  store(state);
  return renderRouter("src/app", { initialUrl });
};

const press = (label: string) => fireEvent.press(screen.getByRole("button", { name: label }));
const type = (label: string, text: string) =>
  fireEvent.changeText(screen.getByLabelText(label), text);

test("an adult joins the robot, types the code once and gives it the home network", async () => {
  await show(empty, "/pair");
  await type("Mot de passe du Wi-Fi provisoire", "provisoire");
  await press("Rejoindre le Wi-Fi du robot");
  await type("Code à 6 chiffres", "123 456");
  await type("Nom de ce téléphone", "Téléphone de Camille");
  await press("Associer");
  expect(sent.slice(1)).toEqual([
    { type: "joinRobotWifi", password: "provisoire" },
    { type: "pair", address: null, code: "123456", name: "Téléphone de Camille" },
  ]);

  await publish({ ...empty, pairing: "waiting" });
  expect(screen.getByRole("alert")).toHaveTextContent(/Autorisez maintenant ce téléphone/);
  await publish({ ...empty, pairing: { failed: "code" } });
  expect(screen.getByRole("alert")).toHaveTextContent(/Ce code ne convient pas/);

  const joined = { joined: robot.key };
  await publish({ ...withRobot({}, { address: null }), pairing: joined });
  await type("Nom du Wi-Fi", "Maison");
  await type("Mot de passe du Wi-Fi", "secret");
  await press("Envoyer au robot");
  expect(sent.at(-1)).toEqual({
    type: "setWifi",
    robot: robot.key,
    ssid: "Maison",
    password: "secret",
  });
  await publish({ ...withRobot({}), pairing: joined });
  expect(screen).toHavePathname(`/robot/${robot.key}`);
});

test("a link that looks like a button keeps its contrast and opens its screen", async () => {
  await show(empty, "/");
  expect(screen.getByRole("button", { name: "Associer un robot" })).toHaveStyle({
    backgroundColor: colors.accent,
  });
  await press("Associer un robot");
  expect(screen).toHavePathname("/pair");
});

test("each voice route asks for its own consent", async () => {
  await show(withRobot({}, { host: null }), `/robot/${robot.key}/voice`);
  await press("Choisir « Ordinateur du salon »");
  expect(sent).toEqual([{ type: "selectHost", robot: robot.key, device: 2 }]);

  await publish(withRobot({}, { routes: { lan: true, tailscale: false } }));
  expect(
    screen.getByText("Micro autorisé. Il s’ouvre seulement quand Mayoli écoute."),
  ).toBeOnTheScreen();
  await press("Autoriser la voix par Tailscale");
  await press("Retirer l’accord pour le réseau de la maison");
  expect(sent.slice(1)).toEqual([
    { type: "authorize", robot: robot.key, host: 2, network: "tailscale", revision: 7 },
    { type: "revoke", robot: robot.key, host: 2, network: "lan" },
  ]);
  await publish(withRobot({}, { listening: true }));
  expect(screen.getByText("Mayoli écoute")).toBeOnTheScreen();
});

test("a planned change waits, can stop the game, be cancelled or be tried again", async () => {
  const install = {
    id: 4,
    plan: {
      type: "install",
      fingerprint: sheet.fingerprint,
      game: sheet.id,
      title: sheet.title,
      version: 2,
      expected: null,
    },
    trouble: null,
  } as const;
  const url = `/robot/${robot.key}`;
  await show(withRobot({ reach: "offline", changes: [install] }), url);
  expect(screen.getByText(/s’appliquera quand le robot répondra/)).toBeOnTheScreen();
  expect(screen.queryByRole("button", { name: "Arrêter et appliquer" })).toBeNull();
  await publish(withRobot({ changes: [install] }, { playing: true }));
  await press("Arrêter et appliquer");
  await publish(withRobot({ changes: [{ ...install, trouble: "launch" }] }));
  expect(screen.getByRole("alert")).toHaveTextContent(/La version précédente reste en place/);
  await press("Réessayer");
  await press("Annuler ce changement");
  expect(sent).toEqual([
    { type: "apply", robot: robot.key, change: 4, stop: true },
    { type: "apply", robot: robot.key, change: 4, stop: false },
    { type: "cancel", robot: robot.key, change: 4 },
  ]);

  const plan = { type: "revoke", host: 2, network: "lan" } as const;
  await publish(withRobot({ changes: [{ ...install, plan }] }, { playing: true }));
  expect(screen.getByText("Application en cours…")).toBeOnTheScreen();
  expect(screen.queryByRole("button", { name: "Arrêter et appliquer" })).toBeNull();
});

test("an adult gives the address of a robot that never answered", async () => {
  await show(withRobot({ reach: "offline", status: null }), `/robot/${robot.key}`);
  await type("Adresse de secours", "192.168.1.42");
  await press("Enregistrer l’adresse");
  expect(sent).toEqual([{ type: "setAddress", robot: robot.key, address: "192.168.1.42" }]);
});

test("a new device is named before the adult lets it in", async () => {
  const key = "ef".repeat(32);
  const candidate = { name: "Portable", key, controller: false };
  await show(withRobot({}, { candidate }), `/robot/${robot.key}`);
  expect(screen.getByText(/« Portable » demande à comprendre la voix/)).toBeOnTheScreen();
  await press("Autoriser « Portable »");
  await press("Refuser");
  expect(sent).toEqual([
    { type: "approve", robot: robot.key, key },
    { type: "refuse", robot: robot.key, key },
  ]);
});

test("games come from the official folders or from a file on the phone", async () => {
  const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue();
  jest.mocked(getDocumentAsync).mockResolvedValue({
    canceled: false,
    assets: [{ uri: "file:///cache/%C3%89cho.mayoli", name: "Écho.mayoli", lastModified: 0 }],
  });
  await show(empty, "/games");
  await press("Trouver un jeu");
  expect(openURL).toHaveBeenCalledWith("https://github.com/creolabshq/mayoli/tree/main/modules");
  await press("Importer un fichier");
  expect(sent).toEqual([{ type: "import", path: "/cache/Écho.mayoli" }]);

  const alert = jest.spyOn(Alert, "alert").mockReturnValue();
  jest.mocked(getDocumentAsync).mockRejectedValue(new Error("unavailable"));
  await press("Importer un fichier");
  expect(alert).toHaveBeenCalledWith("Import impossible", expect.stringMatching(/plus lisible/));
});

test("a recalled game shows the reason and its reference but no installation", async () => {
  const state = withRobot({
    offers: [{ fingerprint: sheet.fingerprint, installed: false, trouble: "recalled" }],
    recallPending: true,
  });
  const recalled = { ...sheet, blocked: "Consigne dangereuse" };
  await show({ ...state, library: [recalled] }, `/game/${sheet.fingerprint}`);
  expect(screen.getByRole("alert")).toHaveTextContent(/Consigne dangereuse/);
  expect(screen.queryByRole("button", { name: "Installer" })).toBeNull();
  expect(screen.getByText(sheet.fingerprint, { exact: false })).toBeOnTheScreen();
  expect(sent).toEqual([]);
});

test("a game shows its facts before the transfer and never passes for a game checked by Mayoli", async () => {
  const imported = {
    ...sheet,
    authorKey: "ef".repeat(32),
    bundled: false,
    fingerprint: "6a".repeat(32),
  };
  const offers = [{ fingerprint: imported.fingerprint, installed: false, trouble: null }];
  const state = { ...withRobot({ offers }), library: [sheet, imported] };
  await show(state, `/robot/${robot.key}/games`);
  expect(screen.queryByRole("button", { name: "Installer" })).toBeNull();
  await fireEvent.press(screen.getByRole("link", { name: /Voir la fiche/ }));
  expect(screen.getByText(/français/)).toBeOnTheScreen();
  expect(screen.getByText(/Mayoli n’a pas vérifié ce jeu/)).toBeOnTheScreen();
  await press("Installer");
  const plan = {
    type: "install",
    fingerprint: imported.fingerprint,
    game: imported.id,
    title: imported.title,
    version: 2,
    expected: null,
  } as const;
  const changes = [{ id: 1, plan, trouble: null }];
  const planned = withRobot({ changes, offers }, { playing: true });
  await publish({ ...planned, library: [sheet, imported] });
  expect(screen.queryByRole("button", { name: "Installer" })).toBeNull();
  await press("Arrêter et appliquer");
  expect(sent).toEqual([
    { type: "install", robot: robot.key, fingerprint: imported.fingerprint },
    { type: "apply", robot: robot.key, change: 1, stop: true },
  ]);
});

test("an adult prepares the voice on this phone from the network or from files, then tries it", async () => {
  const hosting = (
    voice: State["voice"],
    change: Partial<Status> = {},
    rehearsal: RobotView["rehearsal"] = null,
  ) => ({
    ...withRobot({ rehearsal }, { host: 1, ...change }),
    voice,
  });
  const { size } = empty.voice;
  await show(withRobot({}), `/robot/${robot.key}/voice`);
  expect(screen.queryByRole("button", { name: "Préparer la voix et l’IA" })).toBeNull();
  await press("Choisir « Téléphone de Camille » (ce téléphone)");

  await publish(hosting(empty.voice));
  expect(screen.getByText(/1,76 Go/)).toBeOnTheScreen();
  await press("Préparer la voix et l’IA");
  await publish(hosting({ stage: "preparing", received: 320_000_000, size }));
  expect(screen.getByText(/320 Mo sur 1,76 Go/)).toBeOnTheScreen();
  await press("Arrêter la préparation");
  await publish(hosting(empty.voice));
  const assets = ["luth.gguf", "voix.bin"].map((name) => ({
    uri: `file:///cache/${name}`,
    name,
    lastModified: 0,
  }));
  jest.mocked(getDocumentAsync).mockResolvedValue({ canceled: false, assets });
  await press("Importer les fichiers");
  expect(sent).toEqual([
    { type: "selectHost", robot: robot.key, device: 1 },
    { type: "prepareVoice" },
    { type: "stopPreparing" },
    { type: "importVoice", paths: ["/cache/luth.gguf", "/cache/voix.bin"] },
  ]);

  await publish(hosting({ stage: { failed: "models" }, received: size, size }));
  expect(screen.getByRole("button", { name: "Préparer à nouveau" })).toBeOnTheScreen();
  expect(screen.getByRole("button", { name: "Importer les fichiers" })).toBeOnTheScreen();
  expect(screen.queryByRole("button", { name: "Tester" })).toBeNull();
  await publish(hosting({ stage: "stored", received: size, size }));
  await press("Autoriser la voix sur le réseau de la maison");
  const routes = { lan: true, tailscale: false };
  const ready = { stage: "ready", received: size, size } as const;
  await publish(hosting(ready, { routes }));
  await press("Tester");
  expect(sent.slice(4)).toEqual([
    { type: "authorize", robot: robot.key, host: 1, network: "lan", revision: 7 },
    { type: "rehearse", robot: robot.key },
  ]);
  await publish(hosting(ready, { routes }, "running"));
  expect(screen.getByRole("button", { name: "Essai en cours…" })).toBeDisabled();
  await publish(hosting(ready, { routes }, "passed"));
  expect(screen.getByText(/Essai réussi/)).toBeOnTheScreen();
  await publish(withRobot({}, { host: 2, routes }));
  expect(screen.queryByRole("button", { name: "Tester" })).toBeNull();
});

test("a phone without enough memory guides the adult and keeps the robot settings", async () => {
  const stage = { failed: "memory" } as const;
  const { size } = empty.voice;
  await show(
    { ...withRobot({}, { host: 1 }), voice: { stage, received: size, size } },
    `/robot/${robot.key}/voice`,
  );
  expect(screen.getByRole("alert")).toHaveTextContent(/choisissez un autre appareil/);
  expect(screen.getByRole("button", { name: "Choisir « Ordinateur du salon »" })).toBeOnTheScreen();
  await press("Réessayer");
  expect(sent).toEqual([{ type: "retryVoice" }]);
});

test("a host that already plays is named busy", async () => {
  await show(withRobot({}, { host: 1, hostTrouble: "busy" }), `/robot/${robot.key}`);
  expect(screen.getByText(/Hôte déjà occupé/)).toBeOnTheScreen();
});

test("the screen stays on only while the phone hosts a game or prepares the voice", async () => {
  await show(empty, "/");
  expect(useKeepAwake).not.toHaveBeenCalled();
  await publish({ ...empty, awake: true });
  expect(useKeepAwake).toHaveBeenCalled();
});

test("an easier or harder quiz never asks for more questions than it has", async () => {
  const settings = {
    questions: 9,
    difficulty: "easy",
    attempts: 2,
    hints: 1,
    points_after_hint: 1,
  } as const;
  const games = [{ ...sheet, settings }];
  await show(withRobot({}, { games }), `/robot/${robot.key}/quiz?game=${sheet.id}`);
  await fireEvent.press(screen.getByRole("radio", { name: "Difficile" }));
  await publish(withRobot({}, { games: [{ ...sheet, settings: { ...settings, attempts: 3 } }] }));
  await fireEvent.press(screen.getByRole("radio", { name: "Oui, mais sans point ensuite" }));
  await press("Enregistrer");
  expect(sent).toEqual([
    {
      type: "tune",
      robot: robot.key,
      game: sheet.id,
      settings: {
        ...settings,
        attempts: 3,
        difficulty: "hard",
        questions: 6,
        points_after_hint: 0,
      },
    },
  ]);
});

test("a locked vault stops everything until the adult tries again", async () => {
  await show(null, "/");
  expect(screen.getByRole("alert")).toHaveTextContent(/inaccessibles/);
  store({ ...empty, trouble: "consent" });
  await press("Réessayer");
  expect(screen.getByText(/Rien n’a changé/)).toBeOnTheScreen();
});
