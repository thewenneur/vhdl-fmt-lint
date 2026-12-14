-- One error per marked line.
architecture a of e is
  type r is record       -- no element
  end record;
  constant c__d : integer := 1_;        -- two underlines, a trailing one
  constant m    : integer := 2#11__1#;  -- two underlines
  constant b    : bit_vector := x"_F";  -- a leading underline
begin
  block                  -- no label
  begin
  end block;
  for i in 0 to 1 generate  -- no label
  end generate;
  process
  begin
    if c = 1 then
      null;
    else
      null;
    elsif c = 2 then     -- after `else`
      null;
    end if;
    case c is            -- no alternative
    end case;
  end process;
end;
