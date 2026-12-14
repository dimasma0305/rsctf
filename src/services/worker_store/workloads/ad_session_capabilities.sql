(
    workload.spec ->> 'gameKind' IS DISTINCT FROM 'attackDefense'
    OR workload.desired_state = 'Absent'
    OR node.capabilities @> '{"verifiedFlagDelivery":true}'::jsonb
)
