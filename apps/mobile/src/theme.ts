import { StyleSheet, useColorScheme } from 'react-native';

export function useTheme() {
  const dark = useColorScheme() === 'dark';
  const colors = dark
    ? { bg: '#111311', card: '#1d201d', text: '#eef0ec', dim: '#9aa097', accent: '#8fce8f', onAccent: '#0d1f0d', warn: '#4a3a12' }
    : { bg: '#fafaf7', card: '#ffffff', text: '#1b1d1a', dim: '#666b62', accent: '#2f6b3a', onAccent: '#ffffff', warn: '#fdf0c8' };
  const styles = StyleSheet.create({
    screen: { flex: 1, backgroundColor: colors.bg },
    header: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingHorizontal: 16 },
    title: { fontSize: 26, fontWeight: '700', color: colors.text },
    text: { fontSize: 17, color: colors.text },
    dim: { fontSize: 14, color: colors.dim },
    row: { flexDirection: 'row', alignItems: 'center', gap: 12, paddingHorizontal: 16, minHeight: 52 },
    grow: { flex: 1 },
    done: { textDecorationLine: 'line-through', color: colors.dim },
    box: { width: 26, height: 26, borderRadius: 6, borderWidth: 2, borderColor: colors.accent, alignItems: 'center', justifyContent: 'center' },
    boxOn: { backgroundColor: colors.accent },
    tick: { color: colors.onAccent, fontWeight: '700' },
    input: { fontSize: 17, color: colors.text, backgroundColor: colors.card, borderRadius: 10, paddingHorizontal: 12, minHeight: 48 },
    button: { backgroundColor: colors.accent, borderRadius: 10, paddingHorizontal: 16, minHeight: 48, justifyContent: 'center', alignItems: 'center' },
    buttonText: { color: colors.onAccent, fontSize: 16, fontWeight: '600' },
    link: { color: colors.accent, fontSize: 16, fontWeight: '600', paddingVertical: 12 },
    notice: { backgroundColor: colors.warn, marginHorizontal: 12, marginTop: 8, borderRadius: 10, padding: 12 },
    actions: { flexDirection: 'row', flexWrap: 'wrap', gap: 20 },
    form: { padding: 16, gap: 10 },
    chips: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
    chipBar: { gap: 8, paddingHorizontal: 16, paddingVertical: 6 },
    chip: { borderRadius: 18, borderWidth: 1, borderColor: colors.accent, paddingHorizontal: 12, minHeight: 36, justifyContent: 'center' },
    chipOn: { backgroundColor: colors.accent },
    chipText: { color: colors.accent, fontSize: 15 },
    chipTextOn: { color: colors.onAccent, fontSize: 15, fontWeight: '600' },
    section: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingHorizontal: 16, paddingTop: 12 },
    sectionTitle: { fontSize: 14, fontWeight: '700', color: colors.dim, textTransform: 'uppercase' },
    editor: { flexGrow: 0, maxHeight: '65%' },
    links: { flexDirection: 'row', gap: 20 },
  });
  return { colors, styles };
}
