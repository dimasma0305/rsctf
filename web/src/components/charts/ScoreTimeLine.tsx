import { useMantineColorScheme, useMantineTheme } from '@mantine/core'
import dayjs from 'dayjs'
import type { EChartsOption, SeriesOption } from 'echarts'
import { FC, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { EchartsContainer } from '@Components/charts/EchartsContainer'
import { normalizeLanguage, useLanguage } from '@Utils/I18n'
import { getGameStatus, useGame, useGameStatus } from '@Hooks/useGame'
import { ScoreboardModel, TimeLine, TopTimeLine } from '@Api'

interface TimeLineProps {
  divisionId: number | null
  scoreboard: ScoreboardModel | undefined
}

export const ScoreTimeLine: FC<TimeLineProps> = ({ divisionId, scoreboard }) => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const theme = useMantineTheme()

  const { game } = useGame(numId)

  const { startTime, endTime, finished, now } = useGameStatus(game)
  const startTimeMs = startTime.valueOf()
  const endTimeMs = endTime.valueOf()
  const timelineNowMs = now.startOf('minute').valueOf()
  const timelineNow = dayjs(timelineNowMs)
  const progress = getGameStatus(game, timelineNow).progress

  const totDuration = endTime.diff(startTime, 'd')
  const longGame = totDuration > 14

  const weekProgress = (7 / totDuration) * 100
  const weekStart = progress - weekProgress
  const weekEnd = progress

  // While an event runs, open on the elapsed part instead of mostly-empty future time.
  // The end snaps to 10% bands so the per-minute clock does not keep resetting a user's zoom.
  const elapsedEnd = Math.min(100, Math.ceil((progress + 5) / 10) * 10)
  const drawStart = longGame && !finished ? weekStart : 0
  const drawEnd = finished ? 100 : longGame ? weekEnd : elapsedEnd

  const { colorScheme } = useMantineColorScheme()
  const { t } = useTranslation()
  const { language } = useLanguage()
  const locale = normalizeLanguage(language)

  const divisionTimelineMap = useMemo(() => {
    const map = new Map<number, TopTimeLine[]>()

    if (!scoreboard?.timelines) return map

    scoreboard.timelines.forEach((item) => {
      const key = item.divisionId ?? 0
      map.set(key, item.teams ?? [])
    })

    return map
  }, [scoreboard?.timelines])

  const selectedDivisionId = useMemo(() => (divisionId === null ? 0 : divisionId), [divisionId])

  const activeTeams = useMemo(() => {
    if (divisionTimelineMap.size === 0) return undefined

    const direct = divisionTimelineMap.get(selectedDivisionId)
    if (direct) return direct

    const overall = divisionTimelineMap.get(0)
    if (overall) return overall

    const iterator = divisionTimelineMap.values().next()
    return iterator.done ? undefined : iterator.value
  }, [divisionTimelineMap, selectedDivisionId])

  const chartData: SeriesOption[] = useMemo(() => {
    if (!activeTeams || !game) return []

    const timeLine = activeTeams
    const current = timelineNow
    const eventEnd = dayjs(endTimeMs)
    const last = finished || eventEnd.diff(current, 's') < 0 ? eventEnd : current

    return [
      {
        type: 'line',
        step: 'end',
        data: [],
        markLine: finished
          ? undefined
          : {
              symbol: 'none',
              // https://echarts.apache.org/en/option.html#series-line.markLine.data
              data: [
                {
                  // xAxis?: string | number, but we need to use a Date object
                  xAxis: last.toDate(),
                  lineStyle: {
                    color: colorScheme === 'dark' ? theme.colors.gray[3] : theme.colors.gray[6],
                    wight: 2,
                  },
                  label: {
                    textBorderWidth: 0,
                    fontWeight: 500,
                    formatter: (time: any) => dayjs(time.value).format('YYYY-MM-DD HH:mm'),
                  },
                },
              ],
            },
      } as SeriesOption,
      ...(timeLine?.map(
        (team) =>
          ({
            type: 'line',
            step: 'end',
            name: team.name,
            data: [
              [dayjs(startTimeMs).toDate(), 0],
              ...(team.items?.map((timeline: TimeLine) => [timeline.time, timeline.score]) ?? []),
              [last.toDate(), (team.items && team.items[team.items.length - 1]?.score) ?? 0],
            ],
          }) satisfies SeriesOption
      ) ?? []),
    ]
  }, [activeTeams, colorScheme, endTimeMs, finished, startTimeMs, theme, timelineNowMs])

  const staticOption: EChartsOption = useMemo(() => {
    const isDark = colorScheme === 'dark'
    const labelColor = isDark ? theme.colors.light[1] : theme.colors.dark[5]
    const lineColor = isDark ? 'rgba(148, 163, 184, 0.14)' : 'rgba(15, 23, 42, 0.12)'
    const backgroundColor = isDark ? theme.colors.gray[6] : theme.colors.light[1]

    return {
      animation: true,
      backgroundColor: 'transparent',
      toolbox: {
        show: true,
        feature: {
          dataZoom: {},
          restore: {},
          saveAsImage: {},
        },
      },
      xAxis: {
        type: 'time',
        min: dayjs(startTimeMs).toDate(),
        max: dayjs(endTimeMs).toDate(),
        axisLine: {
          show: false,
        },
        axisTick: {
          show: false,
        },
        splitLine: {
          show: false,
        },
      },
      yAxis: {
        type: 'value',
        name: t('game.label.score'),
        nameTextStyle: {
          color: labelColor,
          fontWeight: 'normal',
        },
        boundaryGap: [0, '100%'],
        axisLabel: {
          formatter: t('game.label.score_formatter'),
          color: labelColor,
        },
        axisLine: {
          show: false,
        },
        axisTick: {
          show: false,
        },
        max: (value: any) => (Math.floor(value.max / 1000) + 1) * 1000,
        splitLine: {
          show: true,
          lineStyle: {
            color: [lineColor],
            type: 'solid',
          },
        },
      },
      tooltip: {
        trigger: 'axis',
        borderWidth: 0,
        textStyle: {
          fontSize: 12,
          color: labelColor,
        },
        backgroundColor: backgroundColor,
        formatter: (params: any) => {
          if (!Array.isArray(params)) return ''

          // HTML escape helper to prevent XSS
          const escapeHtml = (str: string) => {
            const div = document.createElement('div')
            div.textContent = str
            return div.innerHTML
          }

          let res = `<div><p>${escapeHtml(dayjs(params[0].axisValue).format('YYYY-MM-DD HH:mm'))}</p>`
          params.sort((a, b) => (b.value?.[1] ?? 0) - (a.value?.[1] ?? 0))
          for (const item of params) {
            const rawName = item.seriesName ?? ''
            const name = rawName.length > 20 ? rawName.slice(0, 17) + '...' : rawName
            const escapedName = escapeHtml(name)
            const escapedValue = escapeHtml(String(item.value?.[1] ?? 0))
            res += `<div style="display:flex;justify-content:space-between;gap:1rem">
              <span>${item.marker} ${escapedName}</span>
              <span style="font-weight:bold">${escapedValue}</span>
            </div>`
          }
          res += '</div>'
          return res
        },
        extraCssText: 'max-width: 300px; white-space: normal; word-break: break-all',
      },
      legend: {
        type: 'scroll',
        orient: 'horizontal',
        top: 420,
        textStyle: {
          fontSize: 12,
          color: labelColor,
        },
        formatter: (name: string) => (name.length > 20 ? name.slice(0, 17) + '...' : name),
      },
      grid: {
        top: 50,
        left: 70,
        right: 40,
        bottom: 110,
      },
      dataZoom: [
        {
          type: 'inside',
          start: drawStart,
          end: drawEnd,
          xAxisIndex: 0,
          filterMode: 'none',
        },
        {
          type: 'slider',
          start: drawStart,
          end: drawEnd,
          xAxisIndex: 0,
          showDetail: false,
          bottom: 60,
          height: 20,
        },
        {
          type: 'inside',
          start: 0,
          end: 100,
          yAxisIndex: 0,
          filterMode: 'none',
        },
        {
          type: 'slider',
          start: 0,
          end: 100,
          yAxisIndex: 0,
          showDetail: false,
          right: 10,
          width: 20,
        },
      ],
    } satisfies EChartsOption
  }, [colorScheme, drawEnd, drawStart, endTimeMs, startTimeMs, t, theme])

  const option = useMemo<EChartsOption>(
    () => ({
      ...staticOption,
      series: chartData,
    }),
    [chartData, staticOption]
  )

  // The table owns loading/error feedback. Do not show a blank chart or imply
  // that an unavailable response means the event has no scores.
  if (!scoreboard) return null
  if (!activeTeams?.length) {
    return <Empty title={t('game.timeline.empty_title')} description={t('game.timeline.empty_description')} />
  }

  return (
    <EchartsContainer
      option={option}
      opts={{
        renderer: 'svg',
        locale,
      }}
      style={{
        width: '100%',
        height: '460px',
        display: 'flex',
      }}
    />
  )
}
