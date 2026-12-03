% MATLAB tables, for tests/pure_table.rs
t1 = table([1; 2; 3], int16([4; 5; 6]), 'VariableNames', {'x', 'n'});
t2 = table({'ab'; 'c'}, ["s1"; "s2"], [true; false], [1 2; 3 4], 'VariableNames', {'chars', 'strs', 'flag', 'pair'});
t3 = table([10; 20], 'VariableNames', {'v'}, 'RowNames', {'r1', 'r2'});
t4 = table();
t5 = t1; t5.Properties.Description = 'with metadata'; t5.Properties.VariableUnits = {'m', ''};
tc = {t1, 1};
names = {'t1', 't2', 't3', 't4', 't5', 'tc'};
save('matlab_table_v7.mat', names{:}, '-v7');
save('matlab_table_v73.mat', names{:}, '-v7.3');
save('matlab_table1_v7.mat', 't1', '-v7');
