import { Pressable, Text } from 'react-native';
import { useTheme } from '../theme.ts';

type Props = { label: string; selected?: boolean; onPress: () => void };

export function Chip({ label, selected, onPress }: Props) {
  const { styles } = useTheme();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityState={{ selected: !!selected }}
      style={[styles.chip, selected && styles.chipOn]}
      onPress={onPress}
    >
      <Text style={selected ? styles.chipTextOn : styles.chipText}>{label}</Text>
    </Pressable>
  );
}
