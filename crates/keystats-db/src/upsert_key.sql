INSERT INTO key_b(t,app,key,n,p_n,p_sum,p_min,p_max,g_n,g_sum,g_min) VALUES(?,?,?,?,?,?,?,?,?,?,?)
ON CONFLICT(t,app,key) DO UPDATE SET
 n=n+excluded.n, p_n=p_n+excluded.p_n, p_sum=p_sum+excluded.p_sum,
 p_min=CASE WHEN p_min IS NULL THEN excluded.p_min WHEN excluded.p_min IS NULL THEN p_min ELSE MIN(p_min,excluded.p_min) END,
 p_max=CASE WHEN p_max IS NULL THEN excluded.p_max WHEN excluded.p_max IS NULL THEN p_max ELSE MAX(p_max,excluded.p_max) END,
 g_n=g_n+excluded.g_n, g_sum=g_sum+excluded.g_sum,
 g_min=CASE WHEN g_min IS NULL THEN excluded.g_min WHEN excluded.g_min IS NULL THEN g_min ELSE MIN(g_min,excluded.g_min) END
