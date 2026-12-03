% MATLAB string arrays, for tests/pure_string.rs
s1 = "hello";
s2 = ["a", "bc"; "déf", "🦀"];
s3 = string(missing);
s4 = strings(0, 3);
s5 = "";
s6 = ["x", missing, "z"];
sc = {"in cell", 1};
ss.name = "field";
ss.n = 2;
sa = struct('t', {"one", "two"});
ch = 'chars';
names = {'s1','s2','s3','s4','s5','s6','sc','ss','sa','ch'};
save('matlab_string_v7.mat', names{:}, '-v7');
save('matlab_string_v73.mat', names{:}, '-v7.3');
% strings next to another class of object, which is not decoded
dt = datetime(2020, 1, 2);
save('matlab_string_mixed_v7.mat', 's1', 'dt', 's2', '-v7');
save('matlab_string_mixed_v73.mat', 's1', 'dt', 's2', '-v7.3');
