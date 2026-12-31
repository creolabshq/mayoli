import { type Href, useRouter } from "expo-router";
import { type ComponentProps, type PropsWithChildren, useEffect, useId, useState } from "react";
import {
  AccessibilityInfo,
  KeyboardAvoidingView,
  Text as NativeText,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  TextInput,
  View,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { type Command, send, useMayoli } from "./native/core";
import { colors, fonts } from "./theme";
import { troubles } from "./words";

export const useReducedMotion = () => {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    AccessibilityInfo.isReduceMotionEnabled().then(setReduced);
    const change = AccessibilityInfo.addEventListener("reduceMotionChanged", setReduced);
    return () => change.remove();
  }, []);
  return reduced;
};

export const Text = ({ style, ...props }: ComponentProps<typeof NativeText>) => (
  <NativeText style={[styles.text, style]} {...props} />
);

export const Muted = (props: ComponentProps<typeof NativeText>) => (
  <Text {...props} style={styles.muted} />
);

export const Strong = (props: ComponentProps<typeof NativeText>) => (
  <Text {...props} style={styles.strong} />
);

export const Heading = (props: PropsWithChildren) => (
  <NativeText accessibilityRole="header" style={styles.heading} {...props} />
);

export const Alert = ({ children }: { children: string }) => {
  useEffect(() => {
    if (Platform.OS === "ios") AccessibilityInfo.announceForAccessibility(children);
  }, [children]);
  return (
    <View
      accessibilityLiveRegion="assertive"
      accessibilityRole="alert"
      accessible
      style={styles.alert}
    >
      <Strong>{children}</Strong>
    </View>
  );
};

export const Screen = ({ children }: PropsWithChildren) => {
  const { trouble } = useMayoli();
  const { bottom } = useSafeAreaInsets();
  return (
    <KeyboardAvoidingView
      behavior={Platform.OS === "ios" ? "padding" : undefined}
      keyboardVerticalOffset={96}
      style={styles.page}
    >
      <ScrollView
        contentContainerStyle={[styles.content, { paddingBottom: 32 + bottom }]}
        keyboardShouldPersistTaps="handled"
      >
        {trouble && <Alert>{troubles[trouble]}</Alert>}
        {children}
      </ScrollView>
    </KeyboardAvoidingView>
  );
};

export const Card = ({ children }: PropsWithChildren) => (
  <View style={styles.card}>{children}</View>
);

type ButtonProps = {
  label: string;
  hint?: string;
  main?: boolean;
  disabled?: boolean;
  onPress?: () => void;
};

export const Button = ({ label, hint, main = false, disabled = false, ...props }: ButtonProps) => (
  <Pressable
    accessibilityHint={hint}
    accessibilityRole="button"
    disabled={disabled}
    style={({ pressed }) => [
      styles.button,
      main && styles.main,
      pressed && (main ? styles.mainPressed : styles.pressed),
      disabled && styles.disabled,
    ]}
    {...props}
  >
    <NativeText style={[styles.label, main && styles.mainLabel]}>{label}</NativeText>
  </Pressable>
);

export const Action = ({
  command,
  disabled,
  ...props
}: Omit<ButtonProps, "onPress"> & { command: Command }) => {
  const { busy } = useMayoli();
  return <Button {...props} disabled={busy || disabled} onPress={() => send(command)} />;
};

type RowProps = { href: Href; title: string; detail?: string };

export const Row = ({ href, title, detail }: RowProps) => {
  const router = useRouter();
  return (
    <Pressable
      accessibilityLabel={detail ? `${title}. ${detail}` : title}
      accessibilityRole="link"
      onPress={() => router.push(href)}
      style={({ pressed }) => [styles.row, pressed && styles.pressed]}
    >
      <View style={styles.grow}>
        <Strong>{title}</Strong>
        {detail && <Muted>{detail}</Muted>}
      </View>
      <Strong>›</Strong>
    </Pressable>
  );
};

export const Field = ({
  label,
  hint,
  ...props
}: { label: string; hint?: string } & Omit<ComponentProps<typeof TextInput>, "style">) => {
  const id = useId();
  return (
    <View style={styles.field}>
      <Strong nativeID={id}>{label}</Strong>
      {hint && <Muted>{hint}</Muted>}
      <TextInput
        accessibilityHint={hint}
        accessibilityLabel={label}
        accessibilityLabelledBy={id}
        autoCapitalize="none"
        autoCorrect={false}
        placeholderTextColor={colors.muted}
        selectionColor={colors.accent}
        style={styles.input}
        {...props}
      />
    </View>
  );
};

type ChoiceProps<T> = {
  label: string;
  value: T;
  options: { value: T; label: string; detail?: string }[];
  onChange: (value: T) => void;
  disabled?: boolean;
};

export const Choice = <T extends string | number | boolean>({
  label,
  value,
  options,
  onChange,
  disabled = false,
}: ChoiceProps<T>) => (
  <View accessibilityLabel={label} accessibilityRole="radiogroup" style={styles.field}>
    <Strong>{label}</Strong>
    {options.map((option) => (
      <Pressable
        accessibilityLabel={option.detail ? `${option.label}. ${option.detail}` : option.label}
        accessibilityRole="radio"
        accessibilityState={{ checked: option.value === value, disabled }}
        disabled={disabled}
        key={String(option.value)}
        onPress={() => onChange(option.value)}
        style={({ pressed }) => [styles.option, pressed && styles.pressed]}
      >
        <View style={styles.radio}>{option.value === value && <View style={styles.dot} />}</View>
        <View style={styles.grow}>
          <Text>{option.label}</Text>
          {option.detail && <Muted>{option.detail}</Muted>}
        </View>
      </Pressable>
    ))}
  </View>
);

const styles = StyleSheet.create({
  page: { flex: 1, backgroundColor: colors.page },
  content: { padding: 16, gap: 16, width: "100%", maxWidth: 640, alignSelf: "center" },
  text: { ...fonts.text, color: colors.text, fontSize: 17, lineHeight: 24 },
  muted: { color: colors.muted, fontSize: 15, lineHeight: 21 },
  strong: fonts.strong,
  heading: { ...fonts.title, color: colors.text, fontSize: 22, lineHeight: 28 },
  card: { backgroundColor: colors.surface, borderRadius: 16, padding: 16, gap: 12 },
  alert: {
    backgroundColor: colors.surface,
    borderColor: colors.text,
    borderRadius: 16,
    borderWidth: 2,
    padding: 16,
  },
  button: {
    alignItems: "center",
    borderColor: colors.border,
    borderRadius: 12,
    borderWidth: 1,
    justifyContent: "center",
    minHeight: 48,
    paddingHorizontal: 16,
    paddingVertical: 10,
  },
  main: { backgroundColor: colors.accent, borderColor: colors.accent },
  mainPressed: { backgroundColor: colors.accentPressed },
  pressed: { backgroundColor: colors.pressed },
  disabled: { opacity: 0.5 },
  label: { ...fonts.strong, color: colors.text, fontSize: 17, lineHeight: 24, textAlign: "center" },
  mainLabel: { color: colors.onAccent },
  row: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderRadius: 16,
    flexDirection: "row",
    gap: 12,
    minHeight: 56,
    padding: 16,
  },
  grow: { flex: 1, gap: 2 },
  field: { gap: 6 },
  input: {
    ...fonts.text,
    backgroundColor: colors.surface,
    borderColor: colors.border,
    borderRadius: 12,
    borderWidth: 1,
    color: colors.text,
    fontSize: 17,
    minHeight: 48,
    paddingHorizontal: 12,
    paddingVertical: 10,
  },
  option: {
    alignItems: "center",
    borderRadius: 12,
    flexDirection: "row",
    gap: 12,
    minHeight: 48,
    paddingVertical: 6,
  },
  radio: {
    alignItems: "center",
    borderColor: colors.border,
    borderRadius: 12,
    borderWidth: 2,
    height: 24,
    justifyContent: "center",
    width: 24,
  },
  dot: { backgroundColor: colors.accent, borderRadius: 6, height: 12, width: 12 },
});
