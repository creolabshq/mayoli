import { getDocumentAsync } from "expo-document-picker";
import { Alert } from "react-native";

import { troubles } from "./words";

export const pickFiles = async (multiple: boolean) => {
  try {
    const { assets } = await getDocumentAsync({ copyToCacheDirectory: true, multiple });
    return (assets ?? []).map(({ uri }) => decodeURIComponent(uri.replace("file://", "")));
  } catch {
    Alert.alert("Import impossible", troubles.file);
    return [];
  }
};
