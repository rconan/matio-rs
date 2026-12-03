% Edge cases saved as both -v7 and -v7.3, for tests/pure_v73.rs: each variable must read
% back identically from both files
e30 = zeros(3, 0);
e0c = '';
ecell = cell(0, 2);
estruct = struct('a', {});
cs = {1, 'two'; {3}, struct('x', 4)};
sf.c = {1, 2};
sf.e = [];
sa2 = struct('p', {1, 'q'}, 'r', {[1 2], []});
zi = int16([1+2i 3]);
zs = single(1i);
bm = logical([1 0; 0 1]);
bt = true;
col = [1; 2; 3];
c3 = reshape('abcdefgh', 2, 2, 2);
names = {'e30','e0c','ecell','estruct','cs','sf','sa2','zi','zs','bm','bt','col','c3'};
save('matlab_extra_v7.mat', names{:}, '-v7');
save('matlab_extra_v73.mat', names{:}, '-v7.3');
