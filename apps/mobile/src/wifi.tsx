import { useState } from "react";

import { Action, Field } from "./ui";

export const WifiForm = ({ robot }: { robot: string }) => {
  const [ssid, setSsid] = useState("");
  const [password, setPassword] = useState("");
  return (
    <>
      <Field label="Nom du Wi-Fi" onChangeText={setSsid} value={ssid} />
      <Field
        autoComplete="off"
        label="Mot de passe du Wi-Fi"
        onChangeText={setPassword}
        secureTextEntry
        value={password}
      />
      <Action
        command={{ type: "setWifi", robot, ssid: ssid.trim(), password }}
        disabled={ssid.trim() === ""}
        label="Envoyer au robot"
        main
      />
    </>
  );
};
