import { useKeepAwake } from "expo-keep-awake";
import { Stack } from "expo-router";
import { StatusBar } from "expo-status-bar";
import { useEffect } from "react";
import { StyleSheet, View } from "react-native";

import { open, useCore } from "../native/core";
import { colors, fonts } from "../theme";
import { Alert, Button, useReducedMotion } from "../ui";

const KeepAwake = () => {
  useKeepAwake();
  return null;
};

export default function Layout() {
  const state = useCore();
  const reduced = useReducedMotion();
  useEffect(open, []);
  if (!state) {
    return (
      <View style={styles.closed}>
        <Alert>Les réglages protégés de ce téléphone sont inaccessibles.</Alert>
        <Button label="Réessayer" main onPress={open} />
      </View>
    );
  }
  return (
    <>
      <StatusBar style="dark" />
      {state.awake && <KeepAwake />}
      <Stack
        screenOptions={{
          animation: reduced ? "none" : "default",
          contentStyle: { backgroundColor: colors.page },
          headerBackTitle: "Retour",
          headerShadowVisible: false,
          headerStyle: { backgroundColor: colors.page },
          headerTintColor: colors.text,
          headerTitleStyle: fonts.title,
        }}
      >
        <Stack.Screen name="index" options={{ title: "Mayoli" }} />
        <Stack.Screen name="pair" options={{ title: "Associer un robot" }} />
        <Stack.Screen name="games" options={{ title: "Jeux" }} />
        <Stack.Screen name="licences" options={{ title: "Licences" }} />
        <Stack.Screen name="game/[fingerprint]" options={{ title: "Fiche du jeu" }} />
        <Stack.Screen name="robot/[key]/index" options={{ title: "Robot" }} />
        <Stack.Screen name="robot/[key]/voice" options={{ title: "Voix" }} />
        <Stack.Screen name="robot/[key]/devices" options={{ title: "Appareils" }} />
        <Stack.Screen name="robot/[key]/games" options={{ title: "Jeux du robot" }} />
        <Stack.Screen name="robot/[key]/quiz" options={{ title: "Réglages du quiz" }} />
        <Stack.Screen name="robot/[key]/settings" options={{ title: "Réglages du robot" }} />
      </Stack>
    </>
  );
}

const styles = StyleSheet.create({
  closed: { flex: 1, backgroundColor: colors.page, gap: 16, justifyContent: "center", padding: 24 },
});
