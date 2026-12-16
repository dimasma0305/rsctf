import { NumberInput, SimpleGrid, Stack, Switch, Text } from '@mantine/core'
import { useTranslation } from 'react-i18next'
import { SectionCard } from '@Components/ui/SectionCard'
import type { GameInfoModel } from '@Api'

type Weights = NonNullable<GameInfoModel['overallWeights']>

export const weightTotal = (value: Weights) => value.jeopardy + value.attackDefense + value.koth

interface Props {
  value: GameInfoModel['overallWeights']
  onChange: (value: Weights | null) => void
  disabled: boolean
  started: boolean
  locked: boolean
}

export function OverallWeightsSetting({ value, onChange, disabled, started, locked }: Props) {
  const { t } = useTranslation()
  const total = value && weightTotal(value)
  const labels = {
    jeopardy: 'Jeopardy',
    attackDefense: 'Attack & Defense',
    koth: 'King of the Hill',
  }

  return (
    <SectionCard order={3} title={t('admin.overall_weights.title')}>
      <Stack gap="sm">
        <Switch
          label={t('admin.overall_weights.custom')}
          description={t(value ? 'admin.overall_weights.hint' : 'admin.overall_weights.dynamic')}
          checked={value != null}
          disabled={disabled || locked}
          onChange={(event) =>
            onChange(event.currentTarget.checked ? { jeopardy: 50, attackDefense: 50, koth: 0 } : null)
          }
        />
        {value && (
          <>
            <SimpleGrid cols={{ base: 1, sm: 3 }} spacing="sm">
              {(['jeopardy', 'attackDefense', 'koth'] as const).map((key) => (
                <NumberInput
                  key={key}
                  label={labels[key]}
                  suffix="%"
                  min={0}
                  max={100}
                  allowDecimal={false}
                  allowNegative={false}
                  disabled={disabled || locked}
                  value={value[key]}
                  onChange={(next) => onChange({ ...value, [key]: Number(next) })}
                />
              ))}
            </SimpleGrid>
            <Text size="sm" role="status" c={total === 100 ? 'dimmed' : 'red'}>
              {t('admin.overall_weights.total', { total })}
            </Text>
          </>
        )}
        {started && (
          <Text size="sm" c={locked ? 'dimmed' : 'orange'}>
            {t(locked ? 'admin.overall_weights.locked' : 'admin.overall_weights.live')}
          </Text>
        )}
      </Stack>
    </SectionCard>
  )
}
