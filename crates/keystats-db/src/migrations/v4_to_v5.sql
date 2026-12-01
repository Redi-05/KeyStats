-- v4 -> v5 : t (minute) -> t (10 s) = t*6
INSERT INTO key_b(t,app,key,n) SELECT t*6,app,key,n FROM key_min;
INSERT INTO combo_b(t,app,combo,n) SELECT t*6,app,combo,n FROM combo_min;
INSERT INTO mouse_b(t,app,btn,n) SELECT t*6,app,btn,n FROM mouse_min;
INSERT INTO click_b(t,app,btn,res,cell,n) SELECT t*6,app,btn,0,cell,n FROM cell_min;
INSERT INTO tl_min(t,app,keys,clicks)
  SELECT t,app,SUM(k),SUM(c) FROM (
    SELECT t,app,n AS k,0 AS c FROM key_min
    UNION ALL SELECT t,app,0,n FROM mouse_min WHERE btn IN ('L','R','M','X1','X2'))
  GROUP BY t,app;
INSERT INTO tl_hour(t,app,keys,clicks) SELECT t/60,app,SUM(keys),SUM(clicks) FROM tl_min GROUP BY t/60,app;
DROP TABLE key_min; DROP TABLE combo_min; DROP TABLE mouse_min; DROP TABLE cell_min;
