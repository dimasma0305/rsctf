import body from './adSubmissionExamples.json'

export const adSubmissionBody = body
export const adUnknownFlagsResponse = {
  acceptedCount: 0,
  results: body.flags.map((flag) => ({ flag, status: 'wrong', flagPlantedAtRound: null, message: null })),
}

export const adSubmitCurl = (apiUrl: string, bearer: string) =>
  [
    `curl -X POST ${apiUrl}/Submit \\`,
    `  -H "Authorization: Bearer ${bearer}" \\`,
    '  -H "Content-Type: application/json" \\',
    `  -d '${JSON.stringify(body)}'`,
  ].join('\n')
