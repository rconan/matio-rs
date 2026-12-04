% MATLAB datetime arrays, for tests/pure_datetime.rs
d1 = datetime(2020, 1, 2, 3, 4, 5.25);
d2 = datetime(2021, [1 2; 3 4], 15, 12, 0, 0);
d3 = datetime(2022, 6, 30, 23, 59, 59.123456789, 'TimeZone', 'UTC');
d4 = datetime(2022, 6, 30, 8, 0, 0, 'TimeZone', 'America/New_York');
d5 = [datetime(2000, 1, 1), NaT];
d6 = datetime(1969, 7, 20, 20, 17, 40, 'Format', 'yyyy-MM-dd HH:mm:ss');
d7 = datetime.empty(0, 1);
dc = {d1, 1};
ds.when = d1;
dt = table([1; 2], datetime(2020, 1, [1; 2]), 'VariableNames', {'x', 't'});
names = {'d1','d2','d3','d4','d5','d6','d7','dc','ds','dt'};
save('matlab_datetime_v7.mat', names{:}, '-v7');
save('matlab_datetime_v73.mat', names{:}, '-v7.3');
save('matlab_datetime1_v7.mat', 'd1', '-v7');
% the reference values: milliseconds since 1970-01-01 UTC (posixtime * 1000)
for k = 1:6
  v = eval(names{k});
  if isempty(v.TimeZone), v.TimeZone = 'UTC'; end
  fprintf('%s %s tz=%s fmt=%s\n', names{k}, mat2str(posixtime(v(:)') * 1000, 17), eval([names{k} '.TimeZone']), eval([names{k} '.Format']));
end
