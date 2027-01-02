-- Cada pila contribuye una vez aunque atraviese el puente y el motor.
WITH RECURSIVE frames(root,id) AS (
  SELECT DISTINCT callsite_id, callsite_id FROM heap_profile_allocation
  UNION ALL
  SELECT frames.root, c.parent_id FROM frames
  JOIN stack_profile_callsite c ON c.id = frames.id WHERE c.parent_id IS NOT NULL
), hits AS (
  SELECT frames.root, c.depth, f.rel_pc, substr(m.name,instr(m.name,'!libnegu')+1) AS library,
    row_number() OVER (PARTITION BY frames.root ORDER BY c.depth DESC) AS pos
  FROM frames JOIN stack_profile_callsite c ON c.id = frames.id
  JOIN stack_profile_frame f ON f.id = c.frame_id
  JOIN stack_profile_mapping m ON m.id = f.mapping
  WHERE m.name GLOB '*!libnegu*.so'
)
SELECT a.upid, a.ts, h.library, h.rel_pc, sum(max(a.size,0)) AS allocated, sum(a.size) AS delta
FROM heap_profile_allocation a JOIN hits h ON a.callsite_id=h.root AND h.pos=1
GROUP BY a.upid,a.ts,h.library,h.rel_pc ORDER BY a.upid,a.ts
