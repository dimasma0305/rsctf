AND workload.observed_state = 'Ready'
AND workload.observed_session_epoch = node.session_epoch
AND node.session_id IS NOT NULL
AND node.lease_expires_at > clock_timestamp()
AND node.certificate_expires_at > clock_timestamp()
AND node.administrative_state <> 'Disabled'
AND node.capabilities @> '{
    "ensureWorkload": true,
    "writeFlag": true,
    "tcpProxy": true,
    "inventory": true
}'::jsonb
AND CASE
    WHEN jsonb_typeof(node.capabilities -> 'maxDataLanes') = 'number'
    THEN (node.capabilities ->> 'maxDataLanes')::NUMERIC
         BETWEEN 1 AND 65535
    ELSE FALSE
END
AND CASE
    WHEN jsonb_typeof(
        node.capabilities -> 'maxWorkloadReplicas'
    ) = 'number'
    THEN (node.capabilities ->> 'maxWorkloadReplicas')::NUMERIC =
             TRUNC((node.capabilities ->> 'maxWorkloadReplicas')::NUMERIC)
         AND (node.capabilities ->> 'maxWorkloadReplicas')::NUMERIC
             BETWEEN workload.required_replicas AND 512
    ELSE FALSE
END
